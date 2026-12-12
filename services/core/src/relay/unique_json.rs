//! Shared native request parser. Field names in tool arguments are case-sensitive.
use serde::{
    Deserialize,
    de::{MapAccess, Visitor},
};
use serde_json::{Map, Value, value::RawValue};
use std::collections::{BTreeMap, btree_map::Entry};

// RawValue validates JSON syntax and preserves each value's real token kind.
// Typed maps reject duplicates without interpreting arbitrary_precision's
// private numeric map carrier or reserving any user-controlled object keys.
struct RawObject<'a>(BTreeMap<String, &'a RawValue>);
impl<'de> Deserialize<'de> for RawObject<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = RawObject<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object with unique keys")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
                let mut values = BTreeMap::new();
                while let Some(key) = a.next_key::<String>()? {
                    let Entry::Vacant(entry) = values.entry(key) else {
                        return Err(serde::de::Error::custom("duplicate JSON key"));
                    };
                    entry.insert(a.next_value::<&'de RawValue>()?);
                }
                Ok(RawObject(values))
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Debug)]
pub(crate) enum Error {
    Invalid,
    Depth,
    Nonfinite,
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid
    }
}

pub(crate) fn parse(body: &[u8]) -> Result<Value, Error> {
    decode(serde_json::from_slice(body)?, 0)
}

fn decode(raw: &RawValue, depth: usize) -> Result<Value, Error> {
    let text = raw.get().trim();
    // Each RawValue starts a fresh deserializer. Bound the whole tree here.
    if depth > 128 {
        return Err(Error::Depth);
    }
    match text.as_bytes().first() {
        Some(b'{') => {
            let object: RawObject<'_> = serde_json::from_str(text)?;
            let mut values = Map::new();
            for (key, value) in object.0 {
                values.insert(key, decode(value, depth + 1)?);
            }
            Ok(Value::Object(values))
        }
        Some(b'[') => {
            let values: Vec<&RawValue> = serde_json::from_str(text)?;
            values
                .into_iter()
                .map(|v| decode(v, depth + 1))
                .collect::<Result<_, _>>()
                .map(Value::Array)
        }
        _ => {
            let value: Value = serde_json::from_str(text)?;
            if value.is_number() && !value.as_f64().is_some_and(f64::is_finite) {
                return Err(Error::Nonfinite);
            }
            Ok(value)
        }
    }
}
