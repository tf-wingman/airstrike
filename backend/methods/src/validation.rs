use crate::{implementation, method};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

fn text(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn names(value: &Value, min: usize) -> bool {
    value.as_array().is_some_and(|list| {
        list.len() >= min
            && list.iter().all(text)
            && list
                .iter()
                .filter_map(Value::as_str)
                .collect::<BTreeSet<_>>()
                .len()
                == list.len()
    })
}

/// Check the catalog choice and the technique's parameters. Common case fields
/// (setup, actions, expected values and cleanup) are resolved by the case model.
pub fn validate(id: &str, implementation_id: &str, parameters: &Value) -> Result<()> {
    let implementation = implementation(implementation_id)
        .with_context(|| format!("unknown implementation {implementation_id}"))?;
    validate_parameters(id, parameters)?;
    ensure!(
        implementation.methods.iter().any(|m| m == id),
        "{implementation_id} does not support {id}"
    );
    Ok(())
}

pub(crate) fn validate_parameters(id: &str, parameters: &Value) -> Result<()> {
    let entry = method(id).with_context(|| format!("unknown testing method {id}"))?;
    if id == "pairwise" {
        return crate::pairwise::validate(parameters);
    }
    let params = parameters
        .as_object()
        .context("parameters must be an object")?;
    for key in &entry.required {
        ensure!(params.contains_key(key), "{id} requires {key}");
    }
    for (key, value) in params {
        ensure!(
            entry.required.contains(key)
                || (id == "decision_table" && matches!(key.as_str(), "conditions" | "rows")),
            "unknown {id} parameter {key}"
        );
        let valid = match (id, key.as_str()) {
            ("boundary", "limit") => value.is_number() || text(value),
            ("boundary", "inclusive") => value.is_boolean(),
            ("property", "trials") => value.as_u64().is_some_and(|n| n > 0),
            ("decision_table", "conditions")
            | ("reference", "fields")
            | ("schedule", "orders")
            | ("fuzz", "corpus") => names(value, 1),
            ("schedule", "actors") => names(value, 2),
            ("decision_table", "rows") => value
                .as_array()
                .is_some_and(|rows| !rows.is_empty() && rows.iter().all(Value::is_object)),
            _ => text(value),
        };
        ensure!(valid, "invalid {id} parameter {key}");
    }
    Ok(())
}

/// Check cross-row claims after parameter validation on a serialized variant array.
pub fn validate_variants(id: &str, parameters: &Value, variants: &Value) -> Result<()> {
    ensure!(method(id).is_some(), "unknown testing method {id}");
    let rows = variants.as_array().context("variants must be an array")?;
    if id == "decision_table" {
        decision_table(parameters, rows)?;
    } else if id == "pairwise" {
        crate::pairwise::validate_claim(parameters, rows)?;
    }
    Ok(())
}

fn decision_table(params: &Value, variants: &[Value]) -> Result<()> {
    let mut keys = BTreeSet::new();
    if let Some(conditions) = params.get("conditions") {
        ensure!(names(conditions, 1), "expected distinct condition names");
        keys.extend(
            conditions
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str),
        );
    } else {
        for row in variants {
            if let Some(inputs) = row["inputs"].as_object() {
                keys.extend(inputs.keys().map(String::as_str));
            }
        }
    }
    ensure!(!keys.is_empty(), "decision table has no conditions");
    // Preserve omitted inputs separately from explicit JSON null.
    let condition = |inputs: &Value| {
        let row: Map<_, _> = keys
            .iter()
            .filter_map(|key| inputs.get(key).map(|v| (key.to_string(), v.clone())))
            .collect();
        Value::Object(row)
    };
    let mut effects = BTreeMap::new();
    for variant in variants {
        let key = condition(&variant["inputs"]).to_string();
        if let Some(other) = effects.insert(key.clone(), &variant["expected"]) {
            ensure!(
                other == &variant["expected"],
                "contradictory effects for {key}"
            );
        }
    }
    ensure!(!effects.is_empty(), "decision table has no rows");
    if let Some(rows) = params.get("rows") {
        for row in rows
            .as_array()
            .context("expected an array of decision rows")?
        {
            let required = condition(row);
            ensure!(required == *row, "unknown condition in {row}");
            ensure!(
                effects.contains_key(&required.to_string()),
                "missing decision row {row}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IMPLEMENTATIONS, METHODS, VERSION, catalog, implementations_for};
    use serde_json::json;

    #[test]
    fn every_technique_has_a_valid_example_and_an_implementation() {
        let catalog = catalog();
        assert_eq!(catalog["version"], VERSION);
        assert_eq!(catalog["questions"].as_array().unwrap().len(), 17);
        let mut ids = BTreeSet::new();
        for entry in METHODS.iter() {
            assert!(ids.insert(&entry.id));
            assert_eq!(entry.version, VERSION);
            assert!(!entry.applicability.is_empty() && !entry.instructions.is_empty());
            let paths = implementations_for(&entry.id, &[]).unwrap();
            assert!(!paths.is_empty());
            for path in paths {
                validate(&entry.id, path, &entry.example).unwrap();
                for key in &entry.required {
                    let mut incomplete = entry.example.clone();
                    incomplete.as_object_mut().unwrap().remove(key);
                    assert!(validate(&entry.id, path, &incomplete).is_err());
                }
            }
        }
        ids.clear();
        for entry in IMPLEMENTATIONS.iter() {
            assert!(ids.insert(&entry.id));
            assert_eq!(entry.version, VERSION);
            assert!(entry.methods.iter().all(|id| method(id).is_some()));
            assert!(!entry.observations.is_empty());
        }
    }

    #[test]
    fn choices_filter_by_observation_before_host_availability() {
        assert_eq!(
            implementations_for("schedule", &["return", "order", "effects"]).unwrap(),
            ["direct"]
        );
        assert_eq!(
            implementations_for("schedule", &["reply", "order", "saved"]).unwrap(),
            ["service"]
        );
        assert_eq!(
            implementations_for("recovery", &["output", "effects", "order"]).unwrap(),
            ["worker"]
        );
        assert_eq!(
            implementations_for("example", &["request", "saved"]).unwrap(),
            ["service"]
        );
        assert!(
            implementations_for("example", &["rendered", "saved"])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            implementations_for("workflow", &["installation", "saved"]).unwrap(),
            ["package"]
        );
        assert!(implementations_for("made_up", &[]).is_err());
        assert!(validate("example", "unknown", &json!({})).is_err());
        assert!(validate("schedule", "manual", &method("schedule").unwrap().example).is_err());
    }

    #[test]
    fn reject_plausible_but_mistyped_parameters() {
        let params = json!({"unit":"bytes","limit":0,"inclusive":false});
        validate("boundary", "direct", &params).unwrap();
        for (key, value) in [
            ("unit", json!(" ")),
            ("inclusive", json!("false")),
            ("limit", json!(null)),
            ("extra", json!(2)),
        ] {
            let mut invalid = params.clone();
            invalid[key] = value;
            assert!(validate("boundary", "direct", &invalid).is_err());
        }
        assert!(
            validate(
                "decision_table",
                "service",
                &json!({"conditions":["role","role"]})
            )
            .is_err()
        );
    }

    #[test]
    fn decision_table_reports_missing_and_conflicting_rows() {
        let params = json!({"conditions":["field"],"rows":[{},{"field":null}]});
        let mut rows = json!([
            {"inputs":{"other":1},"expected":{"name":"keep"}},
            {"inputs":{"field":null},"expected":{"name":"clear"}}
        ]);
        validate_variants("decision_table", &params, &rows).unwrap();
        rows[1]["inputs"] = json!({"other":2});
        let conflict = validate_variants("decision_table", &params, &rows).unwrap_err();
        assert!(conflict.to_string().contains("contradictory"));
        rows[1]["expected"] = rows[0]["expected"].clone();
        let missing = validate_variants("decision_table", &params, &rows).unwrap_err();
        assert!(
            missing
                .to_string()
                .contains(r#"missing decision row {"field":null}"#)
        );
    }
}
