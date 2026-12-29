use super::*;
use crate::api::{
    functions::{Close, GetOption},
    types::{Ok as TdOk, OptionValue},
};
use serde::Deserialize;
use std::cell::{Cell, RefCell};

thread_local! {
    static NEXT: Cell<c_int> = const { Cell::new(0) };
    static WIRE: RefCell<Option<CString>> = const { RefCell::new(None) };
}
unsafe extern "C" fn create() -> c_int {
    NEXT.with(|n| {
        n.set(n.get() + 1);
        n.get()
    })
}
unsafe extern "C" fn send(_: c_int, _: *const c_char) {}
unsafe extern "C" fn receive(_: c_double) -> *const c_char {
    WIRE.with(|w| w.borrow().as_ref().map_or(std::ptr::null(), |s| s.as_ptr()))
}
fn fake() -> Native {
    NEXT.with(|n| n.set(0));
    WIRE.with(|w| *w.borrow_mut() = None);
    Native {
        create,
        send,
        receive,
        clients: HashSet::new(),
        seen: HashSet::new(),
        closing: HashSet::new(),
        pending: HashMap::new(),
        next: 0,
        _not_send: PhantomData,
    }
}
fn wire(s: impl AsRef<[u8]>) {
    WIRE.with(|w| *w.borrow_mut() = Some(CString::new(s.as_ref()).unwrap()));
}
#[derive(Deserialize)]
struct Header {
    message: MessageHeader,
}
#[derive(Deserialize)]
struct MessageHeader {
    chat_id: i64,
}

#[test]
fn projection_skips_denied_content_before_explicit_decode() {
    let mut n = fake();
    let id = n.create_client().unwrap();
    let raw = format!(
        r#"{{"@type":"updateNewMessage","@client_id":1,"message":{{"chat_id":72,"content":{{"text":"{}","unrepresentable":1e9999}}}}}}"#,
        "\\u0058".repeat(100_000)
    );
    // This valid JSON cannot be eagerly converted into serde_json::Value.
    assert!(serde_json::from_str::<Value>(&raw).is_err());
    wire(&raw);
    assert_eq!(
        n.receive_projected(0, |e| match e {
            ProjectedEvent::Update { client, update } => {
                assert!(client == id);
                assert_eq!(update.kind(), "updateNewMessage");
                Ok(update.project::<Header>()?.message.chat_id)
            }
            _ => panic!("expected update"),
        })
        .unwrap(),
        Some(72)
    );
    wire(raw);
    assert!(matches!(
        n.receive_projected(0, |e| match e {
            ProjectedEvent::Update { update, .. } => update.decode().map(|_| ()),
            _ => panic!("expected update"),
        }),
        Err(Error::InvalidResponse)
    ));
}

#[test]
fn decoded_duplicate_keys_and_malformed_envelopes_never_reach_projector() {
    let mut n = fake();
    n.create_client().unwrap();
    for bad in [
        r#"{"@client_id":1,"@type":"updateNewMessage","message":{"content":{"text":"a","\u0074ext":"b"}}}"#,
        r#"{"@client_id":1,"@client_id":2,"@type":"updateNewMessage"}"#,
        r#"{"@client_id":1,"@type":"updateNewMessage","@extra":null}"#,
        r#"{"@client_id":1.0,"@type":"updateNewMessage"}"#,
        r#"{"@client_id":1,"@type":false}"#,
        r#"{"@client_id":1,"@type":"updateNewMessage"} false"#,
        r#"{"@client_id":1,"@type":"updateNewMessage","message":{"a":[{"x":1,"x":2}]}}"#,
    ] {
        wire(bad);
        assert!(
            n.receive_projected(0, |_| -> Result<()> {
                panic!("invalid event reached projector")
            })
            .is_err()
        );
    }
    wire(b"{\"@client_id\":1,\"@type\":\"updateNewMessage\",\"text\":\"\xff\"}");
    assert!(matches!(
        n.receive_projected(0, |_| -> Result<()> { panic!("invalid UTF8") }),
        Err(Error::InvalidJson)
    ));
}

#[test]
fn reply_project_consumes_exact_receipt_and_never_wrong_payload() {
    let mut n = fake();
    let first = n.create_client().unwrap();
    let second = n.create_client().unwrap();
    let a = n.send(first, &GetOption { name: "a".into() }).unwrap();
    let b = n.send(second, &GetOption { name: "b".into() }).unwrap();
    wire(r#"{"@client_id":2,"@type":"optionValueString","@extra":"1","value":"wrong client"}"#);
    assert!(matches!(
        n.receive_projected(0, |e| Ok(matches!(e, ProjectedEvent::UnmatchedReply))),
        Ok(Some(true))
    ));
    assert_eq!(n.pending.len(), 2);
    wire(r#"{"@client_id":1,"@type":"optionValueString","@extra":"1","value":"exact"}"#);
    assert!(matches!(
        n.receive_projected(0, |e| match e {
            ProjectedEvent::Reply(r) => {
                assert!(r.matches(&a));
                assert!(!r.matches(&b));
                r.project::<_, OptionValue>(b).map(|_| ())
            }
            _ => panic!("reply"),
        }),
        Err(Error::UnexpectedResponse)
    ));
    assert_eq!(n.pending.len(), 1);
    assert!(n.pending.contains_key(&2));
    wire(r#"{"@client_id":1,"@type":"optionValueString","@extra":"1","value":"stale"}"#);
    assert!(matches!(
        n.receive_projected(0, |e| Ok(matches!(e, ProjectedEvent::UnmatchedReply))),
        Ok(Some(true))
    ));
}

#[test]
fn projected_lifecycle_and_server_error_are_terminal_before_callback() {
    let mut n = fake();
    let id = n.create_client().unwrap();
    let ordinary = n.send(id, &GetOption { name: "x".into() }).unwrap();
    let close = n.send(id, &Close {}).unwrap();
    wire(
        r#"{"@client_id":1,"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed"}}"#,
    );
    assert!(matches!(
        n.receive_projected(0, |_| -> Result<()> { Err(Error::InvalidResponse) }),
        Err(Error::InvalidResponse)
    ));
    assert_eq!(n.client_count(), 0);
    assert_eq!(n.pending.len(), 1);
    wire(format!(
        r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"stale"}}"#,
        ordinary.serial
    ));
    assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
    wire(format!(
        r#"{{"@client_id":1,"@type":"error","@extra":"{}","code":406,"message":"denied sentinel"}}"#,
        close.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |e| match e {
            ProjectedEvent::Reply(r) => r.project::<_, TdOk>(close),
            _ => panic!("reply"),
        }),
        Err(Error::Server { code: 406 })
    ));
    assert!(n.pending.is_empty());
    assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
}

#[test]
fn projection_panic_does_not_resurrect_receipt_and_legacy_receive_still_decodes() {
    let mut n = fake();
    let id = n.create_client().unwrap();
    let a = n.send(id, &GetOption { name: "x".into() }).unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"x"}}"#,
        a.serial
    ));
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| n.receive_projected(
            0,
            |e| -> Result<()> {
                assert!(matches!(e, ProjectedEvent::Reply(_)));
                panic!("fixture")
            }
        )))
        .is_err()
    );
    assert!(n.pending.is_empty());
    assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
    let b = n.send(id, &GetOption { name: "x".into() }).unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"legacy"}}"#,
        b.serial
    ));
    let Ok(Some(Event::Reply(reply))) = n.receive(0) else {
        panic!("legacy reply")
    };
    assert!(matches!(reply.decode(b),Ok(OptionValue::OptionValueString{value}) if value=="legacy"));
}

#[test]
fn malformed_exact_reply_is_retired_without_payload() {
    let mut n = fake();
    let id = n.create_client().unwrap();
    let a = n.send(id, &GetOption { name: "x".into() }).unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@extra":"{}","@type":null,"value":"denied"}}"#,
        a.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |_| -> Result<()> { panic!("malformed reply") }),
        Err(Error::InvalidResponse)
    ));
    assert!(n.pending.is_empty());
    wire(format!(
        r#"{{"@client_id":1,"@extra":"{}","@type":"optionValueString","value":"late"}}"#,
        a.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |e| Ok(matches!(e, ProjectedEvent::UnmatchedReply))),
        Ok(Some(true))
    ));
}
