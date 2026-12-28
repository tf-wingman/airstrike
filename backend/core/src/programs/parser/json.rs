//! Reject contradictory object keys before normalization. A plain JSON
//! Value silently keeps the last occurrence, losing evidence of ambiguity.

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

pub(super) fn read(input: &str) -> Result<Value, String> {
    serde_json::from_str::<Record>(input)
        .map(|v| v.0)
        .map_err(|e| {
            // Payloads can contain credentials. Never forward a parser excerpt.
            format!(
                "Invalid or ambiguous JSON at line {}, column {}",
                e.line(),
                e.column()
            )
        })
}

struct Record(Value);

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(Reader).map(Self)
    }
}

struct Reader;

impl<'de> Visitor<'de> for Reader {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON value with distinct object keys")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_str<E: Error>(self, v: &str) -> Result<Value, E> {
        if v.contains('\0') {
            return Err(E::custom("null character in string"));
        }
        Ok(v.into())
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Value, S::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<Record>()? {
            values.push(value.0);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if key.contains('\0') || values.contains_key(&key) {
                return Err(M::Error::custom("invalid or repeated object key"));
            }
            values.insert(key, map.next_value::<Record>()?.0);
        }
        Ok(Value::Object(values))
    }
}
