//! Borrowed receive envelopes and discriminators, independent of application policy.
use super::*;
use serde::{
    Deserialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{fmt, marker::PhantomData};

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 250_000;
const MAX_KEY_BYTES: usize = 1024;
const MAX_TAG_BYTES: usize = 256;
const MAX_WORK: usize = MAX_JSON * 8;

/// A synchronous event borrowed from the one receive owner. No raw buffer or
/// arbitrary native request interface is exposed.
pub enum ProjectedEvent<'wire> {
    Update {
        client: ClientId,
        update: ProjectedUpdate<'wire>,
    },
    Reply(ProjectedReply<'wire>),
    /// Unknown or retired receipt; no payload is available.
    UnmatchedReply,
}

/// An update that can be selectively decoded into a caller-defined serde
/// projection, then explicitly decoded as the full generated update if needed.
/// No application authorization is implicit in this type.
pub struct ProjectedUpdate<'wire> {
    wire: &'wire str,
    kind: String,
    _not_send: PhantomData<Rc<()>>,
}
impl ProjectedUpdate<'_> {
    pub fn kind(&self) -> &str {
        &self.kind
    }
    /// Only fields selected by the caller's Deserialize implementation are
    /// materialized. The caller must use a narrow projection for private data.
    pub fn project<P: DeserializeOwned>(&self) -> Result<P> {
        decode(self.wire)
    }
    /// Explicit opt-in to full generated update decoding.
    pub fn decode(self) -> Result<Box<Update>> {
        self.project()
    }
}

/// A correlated reply, retired before this value is delivered. The terminal
/// projection or typed decoding consumes this reply and borrows the exact
/// receipt. A wrong receipt remains available to its owner for retirement or
/// its own later matching reply.
pub struct ProjectedReply<'wire> {
    wire: &'wire str,
    client: ClientId,
    serial: u64,
    kind: String,
    server_error: Option<i32>,
    _not_send: PhantomData<Rc<()>>,
}
impl ProjectedReply<'_> {
    /// Wire discriminator; a custom projection must select the expected kind.
    pub fn kind(&self) -> &str {
        &self.kind
    }
    pub fn matches<R>(&self, key: &Pending<R>) -> bool {
        self.client == key.client && self.serial == key.serial
    }
    /// Terminal selective decode for the exact request receipt. Mismatch or
    /// server error never yields the response body.
    pub fn project<R, P: DeserializeOwned>(self, key: &Pending<R>) -> Result<P> {
        self.check_receipt(key)?;
        decode(self.wire)
    }
    /// Terminal metadata-first projection of a single correlated response.
    ///
    /// An application can select a narrow owned metadata projection `H` and
    /// return its approval `A` from the guard. Only then is the caller's
    /// content projection `P` decoded from the same immutable response.
    /// Denial returns `Ok(None)`; receipt mismatch, server error and metadata
    /// decoding failure return an error before the guard runs. This method
    /// consumes the reply even on denial or failure.
    ///
    /// The caller selects both projections and is responsible for validating
    /// the expected response kind and authorization; no policy is implicit.
    pub fn project_guarded<R, H: DeserializeOwned, A, P: DeserializeOwned>(
        self,
        key: &Pending<R>,
        guard: impl FnOnce(H) -> Option<A>,
    ) -> Result<Option<(A, P)>> {
        self.check_receipt(key)?;
        let Some(approval) = guard(decode(self.wire)?) else {
            return Ok(None);
        };
        Ok(Some((approval, decode(self.wire)?)))
    }
    fn check_receipt<R>(&self, key: &Pending<R>) -> Result<()> {
        if !self.matches(key) {
            return Err(Error::UnexpectedResponse);
        }
        if let Some(code) = self.server_error {
            return Err(Error::Server { code });
        }
        Ok(())
    }
    /// Explicit opt-in to the generated response type.
    pub fn decode<R: DeserializeOwned>(self, key: &Pending<R>) -> Result<R> {
        self.project(key)
    }
}
impl ProjectedEvent<'_> {
    // Legacy compatibility: only this explicit full receive path constructs a
    // Value-backed Reply. The projected path never does.
    pub(super) fn into_event(self) -> Result<Event> {
        match self {
            Self::Update { client, update } => Ok(Event::Update {
                client,
                update: update.decode()?,
            }),
            Self::Reply(reply) => Ok(Event::Reply(Reply {
                client: reply.client,
                serial: reply.serial,
                value: if let Some(code) = reply.server_error {
                    serde_json::json!({"@type":"error","code":code})
                } else {
                    decode(reply.wire)?
                },
            })),
            Self::UnmatchedReply => Ok(Event::UnmatchedReply),
        }
    }
}
fn decode<T: DeserializeOwned>(wire: &str) -> Result<T> {
    serde_json::from_str(wire).map_err(|_| Error::InvalidResponse)
}

// A present null @extra is invalid; preserve distinction from absent field.
fn present<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(d).map(Some)
}
#[derive(Deserialize)]
struct Header<'a> {
    #[serde(rename = "@client_id")]
    client: i32,
    #[serde(rename = "@type", borrow, default, deserialize_with = "present")]
    kind: Option<&'a RawValue>,
    #[serde(rename = "@extra", borrow, default, deserialize_with = "present")]
    extra: Option<&'a RawValue>,
}
#[derive(Deserialize)]
struct StateHeader<'a> {
    #[serde(borrow)]
    authorization_state: &'a RawValue,
}
#[derive(Deserialize)]
struct TypeHeader<'a> {
    #[serde(rename = "@type", borrow)]
    kind: &'a RawValue,
}
#[derive(Deserialize)]
struct CodeHeader {
    code: i32,
}
fn tag(raw: &RawValue) -> Result<String> {
    if raw.get().len() > MAX_TAG_BYTES {
        return Err(Error::Limit);
    }
    let s: String = decode(raw.get())?;
    if s.is_empty() {
        return Err(Error::InvalidResponse);
    }
    Ok(s)
}
impl Native {
    pub(super) fn route_wire<'wire>(&mut self, wire: &'wire str) -> Result<ProjectedEvent<'wire>> {
        validate_wire(wire)?;
        let header: Header = serde_json::from_str(wire).map_err(|_| Error::InvalidResponse)?;
        let client = ClientId(header.client);
        if let Some(extra) = header.extra {
            let extra = tag(extra)?;
            let serial = extra
                .parse::<u64>()
                .ok()
                .filter(|n| n.to_string() == extra)
                .ok_or(Error::InvalidResponse)?;
            if !self
                .pending
                .get(&serial)
                .is_some_and(|state| state.client == client)
            {
                tag(header.kind.ok_or(Error::InvalidResponse)?)?;
                return Ok(ProjectedEvent::UnmatchedReply);
            }
            // Once exact correlation succeeds the receipt is terminal, even
            // if metadata validation or caller projection subsequently fails.
            self.pending.remove(&serial);
            let kind = tag(header.kind.ok_or(Error::InvalidResponse)?)?;
            let server_error = if kind == "error" {
                Some(decode::<CodeHeader>(wire)?.code)
            } else {
                None
            };
            return Ok(ProjectedEvent::Reply(ProjectedReply {
                wire,
                client,
                serial,
                kind,
                server_error,
                _not_send: PhantomData,
            }));
        }
        let kind = tag(header.kind.ok_or(Error::InvalidResponse)?)?;
        if !self.clients.contains(&client) {
            return Err(Error::InvalidClient);
        }
        if kind == "updateAuthorizationState" {
            let state: StateHeader =
                serde_json::from_str(wire).map_err(|_| Error::InvalidResponse)?;
            let state: TypeHeader = serde_json::from_str(state.authorization_state.get())
                .map_err(|_| Error::InvalidResponse)?;
            if tag(state.kind)? == "authorizationStateClosed" {
                self.clients.remove(&client);
                self.closing.remove(&client);
                self.pending
                    .retain(|_, state| state.client != client || state.closing);
            }
        }
        Ok(ProjectedEvent::Update {
            client,
            update: ProjectedUpdate {
                wire,
                kind,
                _not_send: PhantomData,
            },
        })
    }
}

// serde_json does the JSON syntax parsing. This tiny lexical guard bounds
// nesting before RawValue's skipping parser runs, bounds encoded key size,
// and rejects unpaired UTF-16 escapes even in ignored values (which serde's
// skip parser otherwise accepts). It does not deserialize any string value.
fn hex4(bytes: &[u8], i: usize) -> Result<u16> {
    let digits = bytes.get(i..i + 4).ok_or(Error::InvalidJson)?;
    digits.iter().try_fold(0u16, |n, &d| {
        let v = match d {
            b'0'..=b'9' => d - b'0',
            b'a'..=b'f' => d - b'a' + 10,
            b'A'..=b'F' => d - b'A' + 10,
            _ => return Err(Error::InvalidJson),
        };
        Ok(n * 16 + u16::from(v))
    })
}
fn lexical_guard(wire: &str) -> Result<()> {
    if wire.len() >= MAX_JSON {
        return Err(Error::Limit);
    }
    let b = wire.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'{' | b'[' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Error::Limit);
                }
            }
            b'}' | b']' => {
                depth = depth.checked_sub(1).ok_or(Error::InvalidJson)?;
            }
            b'"' => {
                let start = i;
                i += 1;
                loop {
                    match *b.get(i).ok_or(Error::InvalidJson)? {
                        b'"' => break,
                        b'\\' => {
                            i += 1;
                            if b.get(i) == Some(&b'u') {
                                let c = hex4(b, i + 1)?;
                                i += 4;
                                if (0xd800..=0xdbff).contains(&c) {
                                    if b.get(i + 1..i + 3) != Some(b"\\u") {
                                        return Err(Error::InvalidJson);
                                    }
                                    let low = hex4(b, i + 3)?;
                                    if !(0xdc00..=0xdfff).contains(&low) {
                                        return Err(Error::InvalidJson);
                                    }
                                    i += 6;
                                } else if (0xdc00..=0xdfff).contains(&c) {
                                    return Err(Error::InvalidJson);
                                }
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                // The parser handles whitespace and JSON grammar; this check
                // avoids decoding an attacker-sized object key.
                let after = b[i + 1..]
                    .iter()
                    .copied()
                    .find(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n'));
                if after == Some(b':') && i - start + 1 > MAX_KEY_BYTES {
                    return Err(Error::Limit);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err(Error::InvalidJson);
    }
    Ok(())
}

// Each RawValue is an immutable borrowed view. We decode only map keys, and
// use serde_json's ignored-value scanner for scalar values. Nested validation
// reparses slices, so cap cumulative input bytes as well as node count/depth.
#[derive(Default)]
struct Budget {
    nodes: usize,
    work: usize,
    failure: Option<Error>,
}
impl Budget {
    fn node(&mut self, raw: &RawValue) -> Result<()> {
        self.nodes += 1;
        self.work = self.work.checked_add(raw.get().len()).ok_or(Error::Limit)?;
        if self.nodes > MAX_NODES || self.work > MAX_WORK {
            return Err(Error::Limit);
        }
        let s = raw.get();
        let first = s.as_bytes().first().ok_or(Error::InvalidJson)?;
        let mut de = serde_json::Deserializer::from_str(s);
        let result = match first {
            b'{' => serde::Deserializer::deserialize_map(&mut de, Structure(self)),
            b'[' => serde::Deserializer::deserialize_seq(&mut de, Structure(self)),
            _ => return Ok(()),
        };
        result.map_err(|_| self.failure.unwrap_or(Error::InvalidJson))?;
        de.end().map_err(|_| Error::InvalidJson)
    }
    fn child<E: de::Error>(&mut self, raw: &RawValue) -> std::result::Result<(), E> {
        self.node(raw).map_err(|err| {
            self.failure = Some(err);
            E::custom("invalid TDLib wire structure")
        })
    }
}
struct Structure<'a>(&'a mut Budget);
impl<'de> Visitor<'de> for Structure<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded TDLib JSON structure")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> std::result::Result<(), M::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = m.next_key::<String>()? {
            if key.len() > MAX_KEY_BYTES {
                self.0.failure = Some(Error::Limit);
                return Err(de::Error::custom("key limit"));
            }
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate key"));
            }
            self.0.child(m.next_value::<&RawValue>()?)?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut s: S) -> std::result::Result<(), S::Error> {
        while let Some(raw) = s.next_element::<&RawValue>()? {
            self.0.child(raw)?;
        }
        Ok(())
    }
}
fn validate_wire(wire: &str) -> Result<()> {
    lexical_guard(wire)?;
    let raw: &RawValue = serde_json::from_str(wire).map_err(|_| Error::InvalidJson)?;
    if !raw.get().starts_with('{') {
        return Err(Error::InvalidResponse);
    }
    Budget::default().node(raw)
}

#[cfg(test)]
mod bounds_tests {
    use super::*;
    #[test]
    fn strict_bounds_and_unicode() {
        assert!(matches!(
            lexical_guard(&" ".repeat(MAX_JSON)),
            Err(Error::Limit)
        ));
        assert!(matches!(
            validate_wire(&format!(
                "{{\"k\":{}0{}}}",
                "[".repeat(MAX_DEPTH),
                "]".repeat(MAX_DEPTH)
            )),
            Err(Error::Limit)
        ));
        assert!(matches!(
            validate_wire(&format!("{{\"{}\":0}}", "x".repeat(MAX_KEY_BYTES))),
            Err(Error::Limit)
        ));
        assert!(matches!(
            validate_wire(r#"{"k":"\uD800"}"#),
            Err(Error::InvalidJson)
        ));
        assert!(matches!(
            validate_wire(r#"{"k":"\uDC00"}"#),
            Err(Error::InvalidJson)
        ));
        assert!(validate_wire(r#"{"k":"\uD83D\uDE00","literal":"\\uD800"}"#).is_ok());
        assert!(matches!(
            validate_wire(r#"{"😀":0,"\uD83D\uDE00":1}"#),
            Err(Error::InvalidJson)
        ));
        let raw: &RawValue = serde_json::from_str("[0]").unwrap();
        let mut work = Budget {
            work: MAX_WORK - 2,
            ..Budget::default()
        };
        assert!(matches!(work.node(raw), Err(Error::Limit)));
        let mut nodes = Budget {
            nodes: MAX_NODES - 1,
            ..Budget::default()
        };
        assert!(matches!(nodes.node(raw), Err(Error::Limit)));
    }
}
