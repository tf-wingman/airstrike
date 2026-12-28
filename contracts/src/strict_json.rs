//! JSON parsing for ingress, redaction and result interpretation.

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

/// Read exactly one JSON value with distinct decoded keys in every object.
/// Returns a data error for duplicate keys. Never expose input excerpts or
/// credential-bearing keys as diagnostics. Callers own size and schema limits.
pub fn strict_json(input: &str) -> serde_json::Result<Value> {
    serde_json::from_str::<StrictJson>(input).map(|v| v.0)
}

/// Serde adapter for extracting JSON without collapsing repeated object keys.
pub struct StrictJson(pub Value);

impl<'de> Deserialize<'de> for StrictJson {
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

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Value, S::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<StrictJson>()? {
            values.push(value.0);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(M::Error::custom("repeated object key"));
            }
            values.insert(key, map.next_value::<StrictJson>()?.0);
        }
        Ok(Value::Object(values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_duplicate_decoded_keys_without_disclosing_them() {
        for input in [
            r#"{"private":1,"private":1}"#,
            r#"[{"private":null,"priv\u0061te":false}]"#,
            r#"{"rows":[{"private":{"x":0},"\u0070rivate":true}]}"#,
            r#"{"\uD83D\uDFE2":1,"🟢":2}"#,
        ] {
            let err = strict_json(input).unwrap_err();
            assert!(err.is_data(), "{err}");
            assert!(!err.to_string().contains("private"));
        }
    }

    #[test]
    fn allows_separate_objects_and_preserves_scalar_types() {
        let input = r#" [{"a":true}, {"a":-3}, {"a":2.5},null,"\u0078",18446744073709551615] "#;
        assert_eq!(
            strict_json(input).unwrap(),
            json!([{"a":true},{"a":-3},{"a":2.5},null,"x",u64::MAX])
        );
        assert_eq!(strict_json(" null\n").unwrap(), Value::Null);
        assert!(strict_json("{").unwrap_err().is_eof());
        assert!(strict_json("{}\n{}").unwrap_err().is_syntax());
    }
}
