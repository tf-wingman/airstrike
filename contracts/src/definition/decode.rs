use serde::de::{Deserialize, Deserializer, MapAccess, Visitor, value::MapAccessDeserializer};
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

#[cfg(test)]
mod tests {
    use crate::{Definition, SaveDefinition};
    use serde_json::{from_str, from_value, json};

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
