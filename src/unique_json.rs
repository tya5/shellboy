use serde_json::{Value, value::RawValue};
use std::collections::BTreeMap;

pub(crate) fn parse(bytes: &[u8]) -> serde_json::Result<Value> {
    materialize(serde_json::from_slice(bytes)?, 127, &|_| None)
}

pub(crate) fn materialize(
    raw: &RawValue,
    depth: usize,
    number: &impl Fn(&str) -> Option<serde_json::Number>,
) -> serde_json::Result<Value> {
    let invalid = |msg| <serde_json::Error as serde::de::Error>::custom(msg);
    let text = raw.get();
    match text.as_bytes()[0] {
        b'{' | b'[' if depth == 0 => Err(invalid("JSON exceeds its nesting limit")),
        b'{' => serde_json::from_str::<RawMembers<'_>>(text)?
            .unique()
            .map_err(|_| invalid("duplicate object key"))?
            .into_iter()
            .map(|(key, child)| Ok((key, materialize(child, depth - 1, number)?)))
            .collect::<serde_json::Result<serde_json::Map<_, _>>>()
            .map(Value::Object),
        b'[' => serde_json::from_str::<Vec<&RawValue>>(text)?
            .into_iter()
            .map(|child| materialize(child, depth - 1, number))
            .collect::<serde_json::Result<Vec<_>>>()
            .map(Value::Array),
        b'-' | b'0'..=b'9' => {
            let value: Value = serde_json::from_str(text)?;
            Ok(number(text).map(Value::Number).unwrap_or(value))
        }
        _ => serde_json::from_str(text),
    }
}

/// Retains source members through command classification, including duplicates.
pub(crate) struct RawMembers<'a>(pub Vec<(String, &'a serde_json::value::RawValue)>);
impl<'a> RawMembers<'a> {
    pub(crate) fn unique(self) -> Result<BTreeMap<String, &'a RawValue>, ()> {
        let mut map = BTreeMap::new();
        for (key, raw) in self.0 {
            if map.insert(key, raw).is_some() {
                return Err(());
            }
        }
        Ok(map)
    }
}
impl<'de> serde::Deserialize<'de> for RawMembers<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> serde::de::Visitor<'de> for Object {
            type Value = RawMembers<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    members.push(pair);
                }
                Ok(RawMembers(members))
            }
        }
        deserializer.deserialize_map(Object)
    }
}
