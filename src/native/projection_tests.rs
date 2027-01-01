use super::*;
use crate::api::{
    functions::{Close, GetMessage, GetOption},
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
unsafe extern "C" fn execute(_: *const c_char) -> *const c_char {
    std::ptr::null()
}
fn fake() -> Native {
    NEXT.with(|n| n.set(0));
    WIRE.with(|w| *w.borrow_mut() = None);
    Native {
        create,
        send,
        receive,
        execute,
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
#[test]
fn synchronous_html_parse_is_typed_and_does_not_submit_a_client_request() {
    use crate::api::types::{FormattedText, TextEntity, TextEntityType};
    unsafe extern "C" fn parse(request: *const c_char) -> *const c_char {
        let request = unsafe { std::ffi::CStr::from_ptr(request) };
        let Ok(value) = serde_json::from_slice::<Value>(request.to_bytes()) else {
            return std::ptr::null();
        };
        // Only the synchronous fixed HTML request is accepted by this fixture.
        if value
            == serde_json::json!({"@type":"parseTextEntities", "text":"🦀 <b>hello</b>", "parse_mode":{"@type":"textParseModeHTML"}})
        {
            c"{\"@type\":\"formattedText\",\"text\":\"🦀 hello\",\"entities\":[{\"@type\":\"textEntity\",\"offset\":3,\"length\":5,\"type\":{\"@type\":\"textEntityTypeBold\"}}]}".as_ptr()
        } else if value["text"] == "invalid" {
            c"{\"@type\":\"error\",\"code\":400,\"message\":\"redacted fixture\"}".as_ptr()
        } else {
            std::ptr::null()
        }
    }
    let mut native = fake();
    native.execute = parse;
    let FormattedText::FormattedText { text, entities } = native
        .parse_telegram_html("🦀 <b>hello</b>".into())
        .unwrap();
    assert_eq!(text, "🦀 hello");
    let Some(TextEntity::TextEntity {
        offset,
        length,
        r#type,
    }) = entities[0].as_deref()
    else {
        panic!("missing typed entity")
    };
    assert_eq!((*offset, *length), (3, 5));
    assert!(matches!(
        r#type.as_deref(),
        Some(TextEntityType::TextEntityTypeBold)
    ));
    assert!(matches!(
        native.parse_telegram_html("invalid".into()),
        Err(Error::Server { code: 400 })
    ));
    assert!(matches!(
        native.parse_telegram_html("other".into()),
        Err(Error::InvalidResponse)
    ));
    assert_eq!(native.client_count(), 0);
    assert!(native.pending.is_empty());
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
                r.project::<_, OptionValue>(&b).map(|_| ())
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

// A message reply carries authorization metadata and private content in one
// native response. Exercise the public send/receive route, not a fabricated
// ProjectedReply.
#[derive(Deserialize)]
struct MessageTarget {
    chat_id: crate::Int53,
    id: crate::Int53,
}

struct NeverDecode;
impl<'de> Deserialize<'de> for NeverDecode {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> std::result::Result<Self, D::Error> {
        panic!("unexpected response projection")
    }
}

#[test]
fn guarded_reply_skips_projections_for_wrong_receipt_and_server_error() {
    let mut n = fake();
    let client = n.create_client().unwrap();
    let request = GetMessage {
        chat_id: crate::Int53::new(-72).unwrap(),
        message_id: crate::Int53::new(42).unwrap(),
    };
    let a = n.send(client, &request).unwrap();
    let b = n.send(client, &request).unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@type":"message","@extra":"{}","chat_id":-72,"id":42}}"#,
        a.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |event| match event {
            ProjectedEvent::Reply(reply) => {
                reply.project_guarded::<_, NeverDecode, (), NeverDecode>(&b, |_| {
                    panic!("mismatched receipt reached guard")
                })
            }
            _ => panic!("reply"),
        }),
        Err(Error::UnexpectedResponse)
    ));
    assert!(n.pending.contains_key(&b.serial));
    wire(format!(
        r#"{{"@client_id":1,"@type":"error","@extra":"{}","code":406,"message":"redacted"}}"#,
        b.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |event| match event {
            ProjectedEvent::Reply(reply) => {
                reply.project_guarded::<_, NeverDecode, (), NeverDecode>(&b, |_| {
                    panic!("server error reached guard")
                })
            }
            _ => panic!("reply"),
        }),
        Err(Error::Server { code: 406 })
    ));
    assert!(n.pending.is_empty());
}

#[test]
fn guarded_reply_denial_does_not_deserialize_body_or_restore_receipt() {
    let mut n = fake();
    let client = n.create_client().unwrap();
    let receipt = n
        .send(
            client,
            &GetMessage {
                chat_id: crate::Int53::new(-72).unwrap(),
                message_id: crate::Int53::new(42).unwrap(),
            },
        )
        .unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@type":"message","@extra":"{}","chat_id":-72,"id":42,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"private","entities":[]}}}}}}"#,
        receipt.serial
    ));
    let called = Cell::new(false);
    assert!(matches!(
        n.receive_projected(0, |event| match event {
            ProjectedEvent::Reply(reply) => {
                reply.project_guarded::<_, MessageTarget, (), NeverDecode>(&receipt, |header| {
                    assert_eq!((header.chat_id.get(), header.id.get()), (-72, 42));
                    called.set(true);
                    None
                })
            }
            _ => panic!("reply"),
        }),
        Ok(Some(None))
    ));
    assert!(called.get());
    assert!(n.pending.is_empty());
    assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
}

#[test]
fn guarded_reply_decodes_content_after_approval_from_same_response() {
    thread_local! {
        static APPROVED: Cell<bool> = const { Cell::new(false) };
    }
    struct Approved(i64);
    #[derive(Deserialize)]
    struct Body {
        #[serde(deserialize_with = "after_approval")]
        content: crate::api::types::MessageContent,
    }
    fn after_approval<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<crate::api::types::MessageContent, D::Error> {
        assert!(APPROVED.with(Cell::get));
        Deserialize::deserialize(d)
    }

    APPROVED.with(|state| state.set(false));
    let mut n = fake();
    let client = n.create_client().unwrap();
    let receipt = n
        .send(
            client,
            &GetMessage {
                chat_id: crate::Int53::new(-72).unwrap(),
                message_id: crate::Int53::new(42).unwrap(),
            },
        )
        .unwrap();
    wire(format!(
        r#"{{"@client_id":1,"@type":"message","@extra":"{}","chat_id":-72,"id":42,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"approved","entities":[]}}}}}}"#,
        receipt.serial
    ));
    let (approval, body) = n
        .receive_projected(0, |event| match event {
            ProjectedEvent::Reply(reply) => reply
                .project_guarded::<_, MessageTarget, Approved, Body>(&receipt, |header| {
                    assert_eq!((header.chat_id.get(), header.id.get()), (-72, 42));
                    APPROVED.with(|state| state.set(true));
                    Some(Approved(header.id.get()))
                }),
            _ => panic!("reply"),
        })
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(approval.0, 42);
    assert!(matches!(
        body.content,
        crate::api::types::MessageContent::MessageText { text, .. }
            if matches!(text.as_deref(), Some(crate::api::types::FormattedText::FormattedText { text, .. }) if text == "approved")
    ));
    assert!(n.pending.is_empty());
    assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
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
            ProjectedEvent::Reply(r) => r.project::<_, TdOk>(&close),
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
    assert!(
        matches!(reply.decode(&b),Ok(OptionValue::OptionValueString{value}) if value=="legacy")
    );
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

#[test]
fn mismatched_projected_receipt_retains_exact_permit_and_capacity() {
    let mut n = fake();
    let first = n.create_client().unwrap();
    let second = n.create_client().unwrap();
    let request = GetOption {
        name: "fixture".into(),
    };
    let a = n.send(first, &request).unwrap();
    let b = n.send(second, &request).unwrap();
    let mut outstanding = (2..MAX_PENDING)
        .map(|_| n.send(first, &request).unwrap())
        .collect::<Vec<_>>();
    assert!(matches!(n.send(first, &request), Err(Error::Limit)));

    wire(format!(
        r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"wrong receipt"}}"#,
        a.serial
    ));
    assert!(matches!(
        n.receive_projected(0, |event| match event {
            ProjectedEvent::Reply(reply) => reply.project::<_, OptionValue>(&b),
            _ => panic!("reply"),
        }),
        Err(Error::UnexpectedResponse)
    ));
    assert_eq!(n.pending.len(), MAX_PENDING - 1);
    assert!(!n.pending.contains_key(&a.serial));
    assert!(n.pending.contains_key(&b.serial));
    // The incorrect permit must remain owned by the caller and usable to
    // retire the exact outstanding request, releasing that capacity.
    let b_serial = b.serial;
    n.retire(b);
    assert_eq!(n.pending.len(), MAX_PENDING - 2);
    outstanding.push(n.send(first, &request).unwrap());
    outstanding.push(n.send(first, &request).unwrap());
    assert!(matches!(n.send(first, &request), Err(Error::Limit)));

    for (client, serial) in [(1, a.serial), (2, b_serial)] {
        wire(format!(
            r#"{{"@client_id":{client},"@type":"optionValueString","@extra":"{serial}","value":"late"}}"#
        ));
        assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
    }
    for pending in outstanding {
        n.retire(pending);
    }
    assert!(n.pending.is_empty());
}

#[test]
fn mismatched_full_and_projected_decode_preserve_exact_later_reply() {
    for projected in [false, true] {
        let mut n = fake();
        let id = n.create_client().unwrap();
        let request = GetOption {
            name: "fixture".into(),
        };
        let a = n.send(id, &request).unwrap();
        let b = n.send(id, &request).unwrap();
        wire(format!(
            r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"other"}}"#,
            a.serial
        ));
        let result = if projected {
            n.receive_projected(0, |event| match event {
                ProjectedEvent::Reply(reply) => reply.decode(&b),
                _ => panic!("reply"),
            })
        } else {
            match n.receive(0).unwrap().unwrap() {
                Event::Reply(reply) => reply.decode(&b).map(Some),
                _ => panic!("reply"),
            }
        };
        assert!(matches!(result, Err(Error::UnexpectedResponse)));
        assert!(n.pending.contains_key(&b.serial));
        wire(format!(
            r#"{{"@client_id":1,"@type":"optionValueString","@extra":"{}","value":"exact"}}"#,
            b.serial
        ));
        let result = if projected {
            n.receive_projected(0, |event| match event {
                ProjectedEvent::Reply(reply) => reply.decode(&b),
                _ => panic!("reply"),
            })
        } else {
            match n.receive(0).unwrap().unwrap() {
                Event::Reply(reply) => reply.decode(&b).map(Some),
                _ => panic!("reply"),
            }
        };
        assert!(
            matches!(result, Ok(Some(OptionValue::OptionValueString{value})) if value=="exact")
        );
        assert!(n.pending.is_empty());
        assert!(matches!(n.receive(0), Ok(Some(Event::UnmatchedReply))));
        n.retire(b);
        assert!(n.pending.is_empty());
    }
}

#[test]
fn application_denial_is_distinct_from_outer_receive_error() {
    let mut n = fake();
    let id = n.create_client().unwrap();
    let called = Cell::new(false);
    // Even an authority-changing event can be structurally invalid and
    // never reach the callback. The application cannot interpret outer
    // Error as an ordinary policy denial or evidence that authority remains.
    wire(
        r#"{"@client_id":1,"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed","@type":"authorizationStateReady"}}"#,
    );
    assert!(matches!(
        n.receive_projected(0, |_| -> Result<()> {
            called.set(true);
            Ok(())
        }),
        Err(Error::InvalidResponse) | Err(Error::InvalidJson)
    ));
    assert!(!called.get());
    // An explicit inner decision, unlike outer receive failure, proves the
    // application callback observed valid routed metadata.
    wire(r#"{"@client_id":1,"@type":"updateNewMessage"}"#);
    let result = n.receive_projected(0, |event| match event {
        ProjectedEvent::Update { client, update } => {
            assert!(client == id);
            assert_eq!(update.kind(), "updateNewMessage");
            Ok(Err::<(), _>("application policy denied"))
        }
        _ => panic!("update"),
    });
    assert!(matches!(result, Ok(Some(Err("application policy denied")))));
    wire(r#"{"@client_id":1,"@type":"updateNewMessage"}"#);
    assert!(matches!(
        n.receive_projected(0, |_| -> Result<()> { Err(Error::InvalidResponse) }),
        Err(Error::InvalidResponse)
    ));
}
