//! Typed Rust declarations from pinned official TDLib and an optional modern JSON ABI.
//! No downloads, client creation, or network operation occurs by default.
#[rustfmt::skip]
pub mod api;
#[cfg(feature = "native")]
pub mod native;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};

/// Exact upstream build expected by the optional native interface.
pub const TD_VERSION: &str = "1.8.72";
pub const TD_COMMIT: &str = "13dc0eb1222c037858df722cb0141ec436bb23b2";

mod sealed {
    pub trait Sealed {}
}
/// A generated request with its response type and exact TL method name.
/// Only requests generated from the pinned schema implement this trait.
pub trait Request: Serialize + sealed::Sealed {
    type Response: DeserializeOwned;
    const METHOD: &'static str;
}
/// Signed TDLib integer constrained to the exact JSON-safe 53-bit range.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Int53(i64);
impl Int53 {
    pub const fn new(value: i64) -> Option<Self> {
        if value >= -9_007_199_254_740_991 && value <= 9_007_199_254_740_991 {
            Some(Self(value))
        } else {
            None
        }
    }
    pub const fn get(self) -> i64 {
        self.0
    }
}
impl Serialize for Int53 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(self.0)
    }
}
impl<'de> Deserialize<'de> for Int53 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let val = i64::deserialize(d)?;
        Self::new(val).ok_or_else(|| serde::de::Error::custom("TDLib int53 out of range"))
    }
}
/// TDLib represents signed 64-bit values as decimal strings in JSON.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Int64(pub i64);
impl Serialize for Int64 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.to_string())
    }
}
impl<'de> Deserialize<'de> for Int64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let val = String::deserialize(d)?;
        let parsed: i64 = val
            .parse()
            .map_err(|_| serde::de::Error::custom("invalid TDLib int64"))?;
        if val != parsed.to_string() {
            return Err(serde::de::Error::custom("noncanonical TDLib int64"));
        }
        Ok(Self(parsed))
    }
}
/// TDLib represents bytes as standard base64 in JSON.
#[derive(Clone, Eq, PartialEq)]
pub struct Bytes(pub Vec<u8>);
impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(&self.0))
    }
}
impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let val = String::deserialize(d)?;
        let bytes = STANDARD
            .decode(&val)
            .map_err(|_| serde::de::Error::custom("invalid TDLib bytes"))?;
        if STANDARD.encode(&bytes) != val {
            return Err(serde::de::Error::custom("noncanonical TDLib base64"));
        }
        Ok(Self(bytes))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use api::{functions::*, types::*};
    #[test]
    fn request_and_response_wire() {
        let req = GetOption {
            name: "version".into(),
        };
        assert_eq!(
            serde_json::to_value(req).unwrap(),
            serde_json::json!({"@type":"getOption","name":"version"})
        );
        let response: OptionValue =
            serde_json::from_str(r#"{"@type":"optionValueString","value":"1.8.73"}"#).unwrap();
        assert!(matches!(response,OptionValue::OptionValueString {value} if value=="1.8.73"));
        let update: Update = serde_json::from_str(r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateWaitTdlibParameters"}}"#).unwrap();
        assert!(
            matches!(update,Update::UpdateAuthorizationState {authorization_state:Some(x)} if matches!(*x,AuthorizationState::AuthorizationStateWaitTdlibParameters))
        );
    }
    #[test]
    fn schema_and_nullable_vectors() {
        let schema = include_str!("../schema/td_api.tl");
        let (constructors, functions) = schema.split_once("---functions---").unwrap();
        let count = |part: &str| {
            part.lines()
                .filter(|line| !line.is_empty() && !line.starts_with("//") && line.ends_with(';'))
                .count()
        };
        // Nine primitive/vector prelude declarations are not object constructors.
        assert_eq!(api::CONSTRUCTOR_COUNT, count(constructors) - 9);
        assert_eq!(api::FUNCTION_COUNT, count(functions));
        let v: Messages =
            serde_json::from_str(r#"{"@type":"messages","total_count":1,"messages":[null]}"#)
                .unwrap();
        assert!(
            matches!(v,Messages::Messages{total_count:1,messages} if messages.len()==1 && messages[0].is_none())
        );
        assert!(serde_json::from_str::<AuthorizationState>(r#"{"@type":"futureState"}"#).is_err());
    }
    #[test]
    fn scalar_encoding() {
        assert!(Int53::new(i64::MAX).is_none());
        assert!(serde_json::from_str::<Int53>("9007199254740992").is_err());
        assert_eq!(
            serde_json::to_string(&Int64(i64::MIN)).unwrap(),
            r#""-9223372036854775808""#
        );
        assert!(serde_json::from_str::<Int64>("42").is_err());
        assert_eq!(
            serde_json::to_string(&Bytes(vec![0, 255])).unwrap(),
            r#""AP8=""#
        );
        assert!(serde_json::from_str::<Bytes>(r#""?""#).is_err());
    }
}
