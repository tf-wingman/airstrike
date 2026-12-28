use serde::de::{
    Deserialize, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor,
    value::MapAccessDeserializer,
};
use std::{fmt, marker::PhantomData};

/// Serde's derived struct visitor accepts a map or a positional sequence.
/// Pass only the map through, retaining duplicate and unknown field checks.
pub(super) fn object<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Named<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON object with named fields")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    input.deserialize_map(Named(PhantomData))
}

/// A few bytes per empty JSON object can otherwise allocate millions of
/// fully defaulted records before validation sees the collection length.
pub(super) fn list<'de, D, T, const MAX: usize>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Limited<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Limited<T, N> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "an array of at most {N} items")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            if let Some(n) = seq.size_hint().filter(|n| *n > N) {
                return Err(A::Error::invalid_length(n, &self));
            }
            let mut items = Vec::new();
            while items.len() < N {
                let Some(item) = seq.next_element()? else {
                    return Ok(items);
                };
                items.push(item);
            }
            if seq.next_element::<IgnoredAny>()?.is_some() {
                return Err(A::Error::invalid_length(N + 1, &self));
            }
            Ok(items)
        }
    }

    input.deserialize_seq(Limited::<T, MAX>(PhantomData))
}

#[cfg(test)]
mod tests {
    use crate::{Definition, SaveDefinition, Step, Task};
    use serde_json::{from_str, from_value, json};

    #[test]
    fn nested_arrays_cannot_outgrow_their_domains() {
        for (group, field, max) in [
            ("resources", "hosts", 1024),
            ("dimensions", "values", 1024),
            ("cases", "hosts", 1024),
            ("cases", "requires", 4096),
            ("cases", "steps", 1024),
            ("campaigns", "cases", 4096),
            ("campaigns", "behaviors", 16384),
        ] {
            let input = json!({group:[{field:vec![json!(null);max+1]}]});
            let error = from_value::<Definition>(input).unwrap_err().to_string();
            assert!(
                error.contains(&format!("at most {max}")),
                "{group}.{field} returned {error}"
            );
        }
        let step = json!({"key":"a","action":"open","task":{"kind":"echo","text":""}});
        for (field, max) in [("behaviors", 16384), ("requires", 1024)] {
            let mut input = step.clone();
            input[field] = json!(vec!["s"; max + 1]);
            assert!(from_value::<Step>(input).is_err());
        }
        let browser =
            |n| json!({"kind":"browser","url":"https://example.org","steps":vec![json!({});n]});
        assert!(from_value::<Task>(browser(256)).is_ok());
        assert!(from_value::<Task>(browser(257)).is_err());
    }

    #[test]
    fn top_level_limits_apply_during_streaming_and_value_decoding() {
        let dimensions = vec![json!({}); 64];
        let boundary = json!({"dimensions": dimensions});
        assert_eq!(
            from_value::<Definition>(boundary).unwrap().dimensions.len(),
            64
        );

        // Stop before expanding or interpreting any surplus record.
        let raw = format!(r#"{{"dimensions":[{}null,invalid"#, "{},".repeat(64));
        assert!(
            from_str::<Definition>(&raw)
                .unwrap_err()
                .to_string()
                .contains("at most 64")
        );
        for (key, max) in [
            ("hosts", 1024),
            ("resources", 4096),
            ("dimensions", 64),
            ("exclusions", 4096),
            ("actions", 16384),
            ("behaviors", 16384),
            ("cases", 4096),
            ("campaigns", 4096),
            ("agents", 1024),
            ("programs", 4096),
        ] {
            let oversized = json!({key: vec![json!(null); max + 1]});
            let error = from_value::<Definition>(oversized).unwrap_err().to_string();
            assert!(
                error.contains(&format!("at most {max}")),
                "{key} returned {error}"
            );
        }
    }

    #[test]
    fn nested_declarations_cannot_be_positional_or_silently_defaulted() {
        for field in [
            "hosts",
            "resources",
            "dimensions",
            "exclusions",
            "actions",
            "behaviors",
            "cases",
            "campaigns",
            "agents",
            "programs",
        ] {
            assert!(
                from_value::<Definition>(json!({field:[[]]})).is_err(),
                "{field}"
            );
        }
        let task = json!({"kind":"echo","text":"hello"});
        for bad in [
            json!({"actions":[["open","Open"]]}),
            json!({"behaviors":[{"check":[]}]}),
            json!({"cases":[{"steps":[["a","","open",[],[],0,task,""]]}]}),
            json!({"cases":[{"steps":[{"action":"open","task":task}]}]}),
            json!({"cases":[{"steps":[{"key":"a","task":task}]}]}),
            json!({"cases":[{"steps":[{"key":"a","action":"open","task":[]}]}]}),
        ] {
            assert!(from_value::<Definition>(bad.clone()).is_err(), "{bad}");
        }
        let good = json!({"cases":[{"steps":[{"key":"a","action":"open","task":task}]}]});
        let definition = from_value::<Definition>(good).unwrap();
        assert_eq!(
            from_value::<Definition>(json!(definition)).unwrap(),
            definition
        );
    }

    #[test]
    fn clearing_a_definition_requires_an_explicit_object() {
        assert_eq!(from_str::<Definition>("{}").unwrap(), Definition::default());
        for invalid in ["[]", "[[]]", r#"{"hosts":[],"hosts":[]}"#, r#"{"typo":[]}"#] {
            assert!(from_str::<Definition>(invalid).is_err(), "{invalid}");
        }
        for invalid in [
            json!([1, {}, "clear"]),
            json!({"revision":1, "reason":"clear"}),
            json!({"revision":1, "reason":"clear", "definition":[]}),
        ] {
            assert!(from_value::<SaveDefinition>(invalid).is_err());
        }
        let save = json!({"revision":1, "reason":"clear", "definition":{}});
        assert_eq!(
            from_value::<SaveDefinition>(save).unwrap().definition,
            Definition::default()
        );
    }
}
