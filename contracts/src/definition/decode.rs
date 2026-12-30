use serde::de::{
    Deserialize, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor,
    value::MapAccessDeserializer,
};
use std::{collections::BTreeMap, fmt, marker::PhantomData};

use super::{
    Filters,
    definition_limits::{DIMENSION_VALUES, DIMENSIONS},
};

/// For fields where omission means inheritance, an explicit null is ambiguous.
pub(super) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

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

/// Limit each object before a repeated key can overwrite a prior decision.
pub(super) fn map<'de, D, T, const MAX: usize>(input: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Limited<T, const N: usize>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Limited<T, N> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "an object of at most {N} entries")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if entries.len() >= N {
                    return Err(A::Error::invalid_length(entries.len() + 1, &self));
                }
                if entries.contains_key(&key) {
                    return Err(A::Error::custom("repeated object key"));
                }
                entries.insert(key, map.next_value()?);
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Limited::<T, MAX>(PhantomData))
}

/// Each filter selects a subset of one declared dimension.
pub(super) fn filters<'de, D: Deserializer<'de>>(input: D) -> Result<Filters, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(transparent)]
    struct Selected(#[serde(deserialize_with = "list::<_, _, DIMENSION_VALUES>")] Vec<String>);

    Ok(map::<_, Selected, DIMENSIONS>(input)?
        .into_iter()
        .map(|(key, values)| (key, values.0))
        .collect())
}

#[cfg(test)]
mod tests {
    use crate::{Definition, MatrixVariant, SaveDefinition, SpecMatrix, Step, Task, digest};
    use serde_json::{from_str, from_value, json};

    #[test]
    fn standalone_tasks_also_require_a_named_kind_and_payload() {
        for positional in [
            json!(["echo", "ok"]),
            json!(["command", "build"]),
            json!(["http", "https://example.org", "", ""]),
            json!(["browser", "https://example.org", [], false]),
            json!(["script", "echo hi"]),
            json!(["agent", "driver", "ask", "adapt"]),
        ] {
            assert!(from_value::<Task>(positional).is_err());
        }
        let command = from_value::<Task>(json!({"kind":"command","command":"build"})).unwrap();
        assert_eq!(
            command,
            Task::Command {
                command: "build".into()
            }
        );
        assert!(from_value::<Task>(json!({"kind":"echo"})).is_err());
        assert!(from_value::<Task>(json!({"kind":"echo","text":"","extra":0})).is_err());
    }

    #[test]
    fn filter_keys_and_values_cannot_outgrow_the_matrix() {
        let repeated = r#"{"cases":[{"when":{"x":["a"],"x":["b"]}}]}"#;
        assert!(from_str::<Definition>(repeated).is_err());
        let mut many = json!({});
        for i in 0..65 {
            many[i.to_string()] = json!(["a"]);
        }
        for key in ["exclusions", "behaviors", "cases", "campaigns"] {
            let item = |when| json!({key:[{"when":when}]});
            let max = item(json!({"x":vec!["a";1024]}));
            assert!(from_value::<Definition>(max).is_ok(), "{key}");
            let extra = item(json!({"x":vec!["a";1025]}));
            assert!(from_value::<Definition>(extra).is_err(), "{key}");
            assert!(
                from_value::<Definition>(item(many.clone())).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn empty_matrices_preserve_historical_wire_shape_and_digests() {
        let old = json!({
            "hosts": [], "resources": [], "dimensions": [], "exclusions": [],
            "actions": [], "behaviors": [], "cases": [], "campaigns": [],
            "agents": [], "programs": []
        });
        let legacy = from_value::<Definition>(old.clone()).unwrap();
        let explicit = from_value::<Definition>(json!({"matrices":[]})).unwrap();
        assert_eq!(legacy, explicit);
        assert_eq!(json!(explicit), old);
        assert_eq!(digest(&legacy), digest(&old));
    }

    #[test]
    fn matrix_profiles_roundtrip_without_changing_legacy_digests() {
        let old = json!({
            "key":"export", "name":"Export", "description":"", "dimensions":["format"],
            "values":{}, "columns":["action:export"], "variants":[]
        });
        let mut matrix = from_value::<SpecMatrix>(old.clone()).unwrap();
        assert!(matrix.profiles.is_empty());
        let mut explicit = old.clone();
        explicit["profiles"] = json!([]);
        assert_eq!(matrix, from_value::<SpecMatrix>(explicit.clone()).unwrap());
        assert_eq!(json!(matrix), old);
        assert_eq!(digest(&matrix), digest(&old));
        explicit["profiles"] = json!([
            {"name":"Text","when":{"format":["csv","txt"]}},
            {"when":{"format":["pdf"]}}
        ]);
        matrix = from_value(explicit.clone()).unwrap();
        explicit["profiles"][1]["name"] = json!("");
        assert_eq!(json!(matrix), explicit);
        assert_ne!(digest(&matrix), digest(&old));
    }

    #[test]
    fn matrix_profiles_require_named_bounded_filters() {
        for invalid in [
            r#"{"profiles":null}"#,
            r#"{"profiles":[[]]}"#,
            r#"{"profiles":[{"name":"no filters"}]}"#,
            r#"{"profiles":[{"when":{},"typo":1}]}"#,
            r#"{"profiles":[{"when":{"x":["a"],"x":["b"]}}]}"#,
        ] {
            assert!(from_str::<SpecMatrix>(invalid).is_err(), "{invalid}");
        }
        let oversized = json!({"profiles":[{"when":{"role":vec!["a";1025]}}]});
        assert!(from_value::<SpecMatrix>(oversized).is_err());
    }

    #[test]
    fn named_matrix_roundtrip_keeps_undecided_and_off_distinct() {
        let table = json!({
            "key": "editor", "name": "Editing", "description": "Check access",
            "origin": "inferred",
            "dimensions": ["role", "os"],
            "values": {"os":["Linux"]},
            "columns": ["action:save","behavior:retained","action:restore","action:archive"],
            "variants": [{
                "config": {"os":"Linux","role":"viewer"},
                "cells": {"action:save":"required","behavior:retained":"off","action:restore":"not_applicable"}
            }]
        });
        let mut definition = from_value::<Definition>(json!({"matrices":[table]})).unwrap();
        assert_eq!(json!(definition)["matrices"][0], table);
        let original = digest(&definition);
        definition.matrices[0].variants[0]
            .cells
            .remove("behavior:retained");
        assert_ne!(digest(&definition), original);
    }

    #[test]
    fn reject_ambiguous_or_oversized_variant_maps() {
        for invalid in [
            r#"{"config":{"os":"Linux","os":"BSD"}}"#,
            r#"{"cells":{"action:save":"off","action:save":"required"}}"#,
            r#"{"cells":{"action:save":"checked"}}"#,
            r#"{"cells":{"action:save":null}}"#,
            r#"{"cells":[]}"#,
            r#"{"cell":{}}"#,
            "[]",
        ] {
            assert!(from_str::<MatrixVariant>(invalid).is_err(), "{invalid}");
        }
        let mut config = json!({});
        for i in 0..65 {
            config[i.to_string()] = json!("value");
        }
        assert!(from_value::<MatrixVariant>(json!({"config":config})).is_err());
        let mut cells = json!({});
        for i in 0..16385 {
            cells[i.to_string()] = json!("required");
        }
        assert!(from_value::<MatrixVariant>(json!({"cells":cells})).is_err());
        let values = json!({"values":{"os":vec!["a";1025]}});
        assert!(from_value::<SpecMatrix>(values).is_err());
    }

    #[test]
    fn nested_arrays_cannot_outgrow_their_domains() {
        for (group, field, max) in [
            ("resources", "hosts", 1024),
            ("dimensions", "values", 1024),
            ("matrices", "dimensions", 64),
            ("matrices", "profiles", 1024),
            ("matrices", "columns", 16384),
            ("matrices", "variants", 16384),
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
            ("matrices", 4096),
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
            "matrices",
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
