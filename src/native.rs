//! Explicit, single-owner native TDLib JSON ABI.
//!
//! The caller selects and trusts an installed native artifact and drives one
//! receive loop. No automatic login, library download, or request retries.
//! A client must be closed using the Close request and the resulting
//! AuthorizationStateClosed update observed before exiting. TDLib owns native
//! actors; dropping this Rust object does not pretend to close them.
use crate::{
    Request, TD_COMMIT, TD_VERSION,
    api::types::{AuthorizationState, Update},
};
use libloading::Library;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ffi::{CString, c_char, c_double, c_int},
    io::{self, Write},
    marker::PhantomData,
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_JSON: usize = 16 * 1024 * 1024;
const MAX_PENDING: usize = 1024;
const MAX_CLIENTS: usize = 32;
const MAX_CLIENTS_LIFETIME: usize = 4096;
static CLAIMED: AtomicBool = AtomicBool::new(false);

type Create = unsafe extern "C" fn() -> c_int;
type Send = unsafe extern "C" fn(c_int, *const c_char);
type Receive = unsafe extern "C" fn(c_double) -> *const c_char;
type Execute = unsafe extern "C" fn(*const c_char) -> *const c_char;

/// Redacted errors. No raw requests, responses, access tokens, or account data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    AlreadyClaimed,
    Load,
    VersionMismatch,
    InvalidJson,
    Limit,
    InvalidClient,
    Closing,
    UnexpectedResponse,
    InvalidResponse,
    Server { code: i32 },
}
type Result<T> = std::result::Result<T, Error>;
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TDLib native error: {self:?}")
    }
}
impl std::error::Error for Error {}

/// Process-local native client ID, minted by this owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientId(i32);

/// One request receipt. Neither cloneable nor reusable after decoding.
pub struct Pending<R> {
    client: ClientId,
    serial: u64,
    _result: PhantomData<fn() -> R>,
}
pub struct Reply {
    client: ClientId,
    serial: u64,
    value: Value,
}
impl Reply {
    /// Match the exact client and receipt; never accept another client's result.
    pub fn matches<R>(&self, key: &Pending<R>) -> bool {
        self.client == key.client && self.serial == key.serial
    }
    pub fn decode<R: DeserializeOwned>(self, key: Pending<R>) -> Result<R> {
        if !self.matches(&key) {
            return Err(Error::UnexpectedResponse);
        }
        if self.value.get("@type").and_then(Value::as_str) == Some("error") {
            let code = self
                .value
                .get("code")
                .and_then(Value::as_i64)
                .and_then(|x| i32::try_from(x).ok())
                .ok_or(Error::InvalidResponse)?;
            // The server's message is intentionally not exposed (notably code 406).
            return Err(Error::Server { code });
        }
        serde_json::from_value(self.value).map_err(|_| Error::InvalidResponse)
    }
}

pub enum Event {
    /// Typed official update; application code must enforce its own permissions.
    Update {
        client: ClientId,
        update: Box<Update>,
    },
    Reply(Reply),
    /// Retired/unknown receipt. Payload is deliberately not exposed.
    UnmatchedReply,
}

#[derive(Clone, Copy)]
struct ReceiptState {
    client: ClientId,
    closing: bool,
}
/// A single receive owner; neither Send, Sync, nor Clone.
/// Native code is kept loaded for process lifetime: TDLib may retain actors.
pub struct Native {
    create: Create,
    send: Send,
    receive: Receive,
    clients: HashSet<ClientId>,
    seen: HashSet<ClientId>,
    closing: HashSet<ClientId>,
    pending: HashMap<u64, ReceiptState>,
    next: u64,
    _not_send: PhantomData<Rc<()>>,
}
impl Native {
    /// Load a trusted absolute native library path once in this process and verify
    /// its reported TDLib version and exact commit before creating any client.
    ///
    /// # Safety
    /// The caller must ensure the path identifies a trustworthy binary, built
    /// against the official TDLib ABI, with trustworthy transitive dependencies.
    /// Loading arbitrary native code can violate memory safety even if reported
    /// version strings match. No other library user may invoke TDLib in parallel.
    pub unsafe fn load(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(Error::Load);
        }
        if CLAIMED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Error::AlreadyClaimed);
        }
        let lib = unsafe { Library::new(path) }.map_err(|_| Error::Load)?;
        // Intentionally retain the library on all later paths, to avoid unloading
        // it while native initialization or actor threads might still run.
        let lib: &'static Library = Box::leak(Box::new(lib));
        let create: Create =
            unsafe { *lib.get(b"td_create_client_id\0").map_err(|_| Error::Load)? };
        let send: Send = unsafe { *lib.get(b"td_send\0").map_err(|_| Error::Load)? };
        let receive: Receive = unsafe { *lib.get(b"td_receive\0").map_err(|_| Error::Load)? };
        let execute: Execute = unsafe { *lib.get(b"td_execute\0").map_err(|_| Error::Load)? };
        for (request, expected) in [
            (
                c"{\"@type\":\"getOption\",\"name\":\"version\"}",
                TD_VERSION,
            ),
            (
                c"{\"@type\":\"getOption\",\"name\":\"commit_hash\"}",
                TD_COMMIT,
            ),
        ] {
            let ptr = unsafe { execute(request.as_ptr()) };
            let val = unsafe { copy_json(ptr) }?.ok_or(Error::VersionMismatch)?;
            if val.get("@type").and_then(Value::as_str) != Some("optionValueString")
                || val.get("value").and_then(Value::as_str) != Some(expected)
            {
                return Err(Error::VersionMismatch);
            }
        }
        // The empty native log stream is global to this process. Fatal native
        // diagnostics and loader diagnostics are outside this guarantee.
        let ptr = unsafe {
            execute(
                c"{\"@type\":\"setLogStream\",\"log_stream\":{\"@type\":\"logStreamEmpty\"}}"
                    .as_ptr(),
            )
        };
        let val = unsafe { copy_json(ptr) }?.ok_or(Error::InvalidResponse)?;
        if val.get("@type").and_then(Value::as_str) != Some("ok") {
            return Err(Error::InvalidResponse);
        }
        Ok(Self {
            create,
            send,
            receive,
            clients: HashSet::new(),
            seen: HashSet::new(),
            closing: HashSet::new(),
            pending: HashMap::new(),
            next: 0,
            _not_send: PhantomData,
        })
    }

    /// Allocate a client. Does not set any account/authentication parameters.
    pub fn create_client(&mut self) -> Result<ClientId> {
        if self.clients.len() >= MAX_CLIENTS || self.seen.len() >= MAX_CLIENTS_LIFETIME {
            return Err(Error::Limit);
        }
        let id = ClientId(unsafe { (self.create)() });
        if id.0 <= 0 || !self.seen.insert(id) || !self.clients.insert(id) {
            return Err(Error::InvalidClient);
        }
        Ok(id)
    }
    /// Submit a typed request once. A returned receipt means local submission
    /// only, not server acceptance. The caller is responsible for deadlines.
    pub fn send<R: Request>(
        &mut self,
        client: ClientId,
        request: &R,
    ) -> Result<Pending<R::Response>> {
        if !self.clients.contains(&client) {
            return Err(Error::InvalidClient);
        }
        if self.closing.contains(&client) {
            return Err(Error::Closing);
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(Error::Limit);
        }
        let serial = self.next.checked_add(1).ok_or(Error::Limit)?;
        let c = encode_request(request, serial, MAX_JSON)?;
        self.next = serial;
        let closing = R::METHOD == "close";
        if closing {
            self.closing.insert(client);
        }
        self.pending
            .insert(serial, ReceiptState { client, closing });
        unsafe {
            (self.send)(client.0, c.as_ptr());
        }
        Ok(Pending {
            client,
            serial,
            _result: PhantomData,
        })
    }
    /// Retire a receipt locally without claiming cancellation of native work.
    /// A later matching reply is ignored, never replayed.
    pub fn retire<R>(&mut self, receipt: Pending<R>) {
        if self
            .pending
            .get(&receipt.serial)
            .is_some_and(|state| state.client == receipt.client)
        {
            self.pending.remove(&receipt.serial);
        }
    }
    /// Receive at most one event (timeout in milliseconds, capped at 1000).
    /// Only this owner can call receive. The native borrowed buffer is copied
    /// and decoded before any subsequent native call.
    pub fn receive(&mut self, timeout_ms: u16) -> Result<Option<Event>> {
        if timeout_ms > 1000 {
            return Err(Error::Limit);
        }
        let ptr = unsafe { (self.receive)(f64::from(timeout_ms) / 1000.0) };
        let Some(value) = unsafe { copy_json(ptr) }? else {
            return Ok(None);
        };
        self.handle_value(value).map(Some)
    }
    fn handle_value(&mut self, value: Value) -> Result<Event> {
        let client = ClientId(
            value
                .get("@client_id")
                .and_then(Value::as_i64)
                .and_then(|x| i32::try_from(x).ok())
                .ok_or(Error::InvalidResponse)?,
        );
        if let Some(extra) = value.get("@extra") {
            let serial = extra
                .as_str()
                .and_then(|x| x.parse::<u64>().ok())
                .filter(|&n| extra.as_str() == Some(n.to_string().as_str()));
            let Some(serial) = serial else {
                return Err(Error::InvalidResponse);
            };
            if !self
                .pending
                .get(&serial)
                .is_some_and(|state| state.client == client)
            {
                return Ok(Event::UnmatchedReply);
            }
            self.pending.remove(&serial);
            return Ok(Event::Reply(Reply {
                client,
                serial,
                value,
            }));
        }
        if !self.clients.contains(&client) {
            return Err(Error::InvalidClient);
        }
        let update: Update = serde_json::from_value(value).map_err(|_| Error::InvalidResponse)?;
        if matches!(&update,Update::UpdateAuthorizationState{authorization_state:Some(state)} if matches!(state.as_ref(),AuthorizationState::AuthorizationStateClosed))
        {
            self.clients.remove(&client);
            self.closing.remove(&client);
            // TDLib promises no further updates, not no replies. Preserve the
            // exact already-submitted Close receipt regardless of observed
            // update/reply ordering; retire all other receipts on Closed.
            self.pending
                .retain(|_, state| state.client != client || state.closing);
        }
        Ok(Event::Update {
            client,
            update: Box::new(update),
        })
    }
    /// Number of currently tracked clients, not proof that native work ended.
    pub fn client_count(&self) -> usize {
        self.clients.len()
    }
}

#[derive(Serialize)]
struct Envelope<'a, R> {
    #[serde(flatten)]
    request: &'a R,
    #[serde(rename = "@extra")]
    extra: String,
}
struct CappedWriter {
    data: Vec<u8>,
    cap: usize,
    exceeded: bool,
}
impl Write for CappedWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.cap.saturating_sub(self.data.len()) {
            self.exceeded = true;
            return Err(io::Error::other("TDLib request limit"));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn encode_request<R: Request>(request: &R, serial: u64, limit: usize) -> Result<CString> {
    let mut writer = CappedWriter {
        data: Vec::new(),
        cap: limit,
        exceeded: false,
    };
    let envelope = Envelope {
        request,
        extra: serial.to_string(),
    };
    if serde_json::to_writer(&mut writer, &envelope).is_err() {
        return Err(if writer.exceeded {
            Error::Limit
        } else {
            Error::InvalidJson
        });
    }
    CString::new(writer.data).map_err(|_| Error::InvalidJson)
}

// SAFETY: TDLib guarantees a NUL-terminated borrowed result valid until the
// next receive/execute on this thread. Scan no further than the configured cap,
// then parse bytes while the pointer is still valid. Never return a borrow.
unsafe fn copy_json(ptr: *const c_char) -> Result<Option<Value>> {
    if ptr.is_null() {
        return Ok(None);
    }
    let p = ptr.cast::<u8>();
    let mut len = 0;
    while len < MAX_JSON {
        if unsafe { p.add(len).read() } == 0 {
            let bytes = unsafe { std::slice::from_raw_parts(p, len) };
            return serde_json::from_slice(bytes)
                .map(Some)
                .map_err(|_| Error::InvalidJson);
        }
        len += 1;
    }
    Err(Error::Limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::OptionValue;
    fn pending(serial: u64, client: i32) -> Pending<OptionValue> {
        Pending {
            client: ClientId(client),
            serial,
            _result: PhantomData,
        }
    }
    fn reply(serial: u64, client: i32, value: Value) -> Reply {
        Reply {
            client: ClientId(client),
            serial,
            value,
        }
    }
    #[test]
    fn exact_receipt_and_redacted_server_error() {
        assert!(
            matches!(reply(7,1,serde_json::json!({"@type":"optionValueString","value":"v"})).decode(pending(7,1)),Ok(OptionValue::OptionValueString{value}) if value=="v")
        );
        assert!(matches!(
            reply(7, 2, Value::Null).decode(pending(7, 1)),
            Err(Error::UnexpectedResponse)
        ));
        assert!(matches!(
            reply(8, 1, Value::Null).decode(pending(7, 1)),
            Err(Error::UnexpectedResponse)
        ));
        assert!(matches!(
            reply(
                7,
                1,
                serde_json::json!({"@type":"error","code":406,"message":"sensitive fixture"})
            )
            .decode(pending(7, 1)),
            Err(Error::Server { code: 406 })
        ));
    }
    #[test]
    fn bounded_serialization_and_close_order() {
        use crate::api::{
            functions::{Close, GetOption},
            types::Ok as TdOk,
        };
        let req = GetOption {
            name: "version".into(),
        };
        let raw = encode_request(&req, 17, 1000).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(raw.as_bytes()).unwrap(),
            serde_json::json!({"@type":"getOption","name":"version","@extra":"17"})
        );
        assert!(matches!(
            encode_request(
                &GetOption {
                    name: "X".repeat(1000)
                },
                17,
                100
            ),
            Err(Error::Limit)
        ));
        unsafe extern "C" fn create() -> c_int {
            1
        }
        unsafe extern "C" fn send(_: c_int, _: *const c_char) {}
        unsafe extern "C" fn receive(_: c_double) -> *const c_char {
            std::ptr::null()
        }
        let mut n = Native {
            create,
            send,
            receive,
            clients: HashSet::new(),
            seen: HashSet::new(),
            closing: HashSet::new(),
            pending: HashMap::new(),
            next: 0,
            _not_send: PhantomData,
        };
        let id = n.create_client().unwrap();
        let ordinary = n.send(id, &req).unwrap();
        let close = n.send(id, &Close {}).unwrap();
        assert!(matches!(n.send(id, &req), Err(Error::Closing)));
        assert!(matches!(n.handle_value(serde_json::json!({"@type":"updateAuthorizationState","@client_id":1,"authorization_state":{"@type":"authorizationStateClosed"}})),Ok(Event::Update{..})));
        assert_eq!(n.client_count(), 0);
        assert!(matches!(n.create_client(), Err(Error::InvalidClient)));
        assert!(matches!(n.handle_value(serde_json::json!({"@type":"optionValueString","@client_id":1,"@extra":ordinary.serial.to_string(),"value":"late"})),Ok(Event::UnmatchedReply)));
        let Ok(Event::Reply(reply)) = n.handle_value(
            serde_json::json!({"@type":"ok","@client_id":1,"@extra":close.serial.to_string()}),
        ) else {
            panic!("close reply");
        };
        assert!(matches!(reply.decode(close), Ok(TdOk::Ok)));
    }
    #[test]
    #[ignore = "requires trusted local official library and explicit network isolation"]
    fn native_version_and_lifecycle() {
        use crate::api::{
            functions::{Close, GetAuthorizationState},
            types::Ok as TdOk,
        };
        assert_eq!(
            std::env::var("TDLIB_NATIVE_SMOKE_OFFLINE").as_deref(),
            Ok("1")
        );
        if cfg!(target_os = "linux") {
            let interfaces = std::fs::read_to_string("/proc/self/net/dev").unwrap();
            let net: Vec<_> = interfaces
                .lines()
                .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()))
                .collect();
            assert_eq!(net, vec!["lo"], "external networking interface present");
        } else if cfg!(target_os = "macos") {
            let result = std::net::TcpListener::bind(("127.0.0.1", 0));
            assert!(
                matches!(result,Err(ref e) if e.kind()==std::io::ErrorKind::PermissionDenied),
                "native smoke must run under a network-denying macOS sandbox"
            );
        } else {
            panic!("no verified offline smoke isolation for this platform");
        }
        let path = std::env::var_os("TDLIB_NATIVE_SMOKE_LIBRARY")
            .expect("explicit trusted library required");
        let mut native = unsafe { Native::load(Path::new(&path)) }.unwrap();
        let id = native.create_client().unwrap();
        let mut get = Some(native.send(id, &GetAuthorizationState {}).unwrap());
        let start = std::time::Instant::now();
        let mut wait_parameters = false;
        while start.elapsed() < std::time::Duration::from_secs(5)
            && (!wait_parameters || get.is_some())
        {
            match native.receive(50).unwrap() {
                Some(Event::Reply(reply)) if get.as_ref().is_some_and(|k| reply.matches(k)) => {
                    assert!(matches!(
                        reply.decode(get.take().unwrap()),
                        Ok(AuthorizationState::AuthorizationStateWaitTdlibParameters)
                    ));
                }
                Some(Event::Update { client, update }) if client == id => {
                    if matches!(*update,Update::UpdateAuthorizationState{authorization_state:Some(ref state)} if matches!(**state,AuthorizationState::AuthorizationStateWaitTdlibParameters))
                    {
                        wait_parameters = true;
                    }
                }
                _ => {}
            }
        }
        assert!(
            get.is_none() && wait_parameters,
            "did not observe pre-parameter lifecycle"
        );
        let mut close = Some(native.send(id, &Close {}).unwrap());
        let start = std::time::Instant::now();
        let mut closed = false;
        while start.elapsed() < std::time::Duration::from_secs(5) && (!closed || close.is_some()) {
            match native.receive(50).unwrap() {
                Some(Event::Reply(reply)) if close.as_ref().is_some_and(|k| reply.matches(k)) => {
                    assert!(matches!(reply.decode(close.take().unwrap()), Ok(TdOk::Ok)))
                }
                Some(Event::Update { client, update }) if client == id => {
                    if matches!(*update,Update::UpdateAuthorizationState{authorization_state:Some(ref state)} if matches!(**state,AuthorizationState::AuthorizationStateClosed))
                    {
                        closed = true;
                    }
                }
                _ => {}
            }
        }
        assert!(
            close.is_none() && closed && native.client_count() == 0,
            "did not observe native close"
        );
    }
    #[test]
    fn native_borrow_is_copied_and_bad_utf8_rejected() {
        let c = CString::new("{\"@type\":\"ok\"}").unwrap();
        let v = unsafe { copy_json(c.as_ptr()) }.unwrap().unwrap();
        drop(c);
        assert_eq!(v["@type"], "ok");
        let c = CString::new(vec![0xff]).unwrap();
        assert!(matches!(
            unsafe { copy_json(c.as_ptr()) },
            Err(Error::InvalidJson)
        ));
        assert!(unsafe { copy_json(std::ptr::null()) }.unwrap().is_none());
    }
}

#[cfg(test)]
mod projection_tests;
