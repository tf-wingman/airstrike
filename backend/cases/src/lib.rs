//! Shared descriptions for review, test generation and execution.
//! A case revision is independent of its schema version and review decision.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::Value;

mod execution;
mod grouping;
pub use grouping::ProcedureAction;
mod readiness;
pub use readiness::{Diagnostic, Mode};
mod resolve;
mod rules;
pub use resolve::ResolvedCase;

/// Draft 2020-12 schemas for the three product repository document types.
pub const CASE_SCHEMA: &str = include_str!("../schemas/case.json");
pub const SUITE_SCHEMA: &str = include_str!("../schemas/suite.json");
pub const PROCEDURE_SCHEMA: &str = include_str!("../schemas/procedure.json");

/// Comparisons supported by the evidence interpreter.
pub const AUTOMATED_COMPARISONS: &[&str] =
    &["eq", "ne", "gt", "ge", "lt", "le", "contains", "matches"];
/// These comparisons need an assigned human judgment.
pub const MANUAL_COMPARISONS: &[&str] = &["manual", "judgment"];

fn version_one() -> u32 {
    1
}

fn required() -> bool {
    true
}

/// One family. The same steps apply to each listed variant.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub schema_version: u32,
    pub id: String,
    pub revision: u32,
    pub title: String,
    pub suite_id: String,
    #[serde(default)]
    pub obligation_ids: Vec<String>,
    #[serde(default)]
    pub guarantee: String,
    #[serde(default)]
    pub basis: String,
    #[serde(default)]
    pub risk: String,
    #[serde(default)]
    pub failure_check: String,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub operation: String,
    #[serde(default)]
    pub boundary: String,
    #[serde(default)]
    pub real_components: Vec<String>,
    #[serde(default)]
    pub replacements: Vec<String>,
    #[serde(default)]
    pub exclusions: Vec<String>,
    #[serde(default)]
    pub method: String,
    #[serde(default = "version_one")]
    pub method_version: u32,
    #[serde(default)]
    pub implementation: String,
    #[serde(default = "version_one")]
    pub implementation_version: u32,
    #[serde(default, deserialize_with = "named")]
    pub parameters: BTreeMap<String, Value>,
    #[serde(default)]
    pub setup: String,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub resources: Vec<String>,
    /// Fixture and rule IDs map to the exact versions used by this revision.
    #[serde(default, deserialize_with = "named")]
    pub fixtures: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "named")]
    pub rules: BTreeMap<String, String>,
    #[serde(default)]
    pub variants: Vec<Variant>,
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub cleanup: String,
}

/// One explicit set of inputs and variant-specific expectations keyed by check ID.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub id: String,
    #[serde(default, deserialize_with = "named")]
    pub inputs: BTreeMap<String, Value>,
    #[serde(default, deserialize_with = "named")]
    pub expected: BTreeMap<String, Value>,
    #[serde(default)]
    pub setup: String,
    #[serde(default = "required")]
    pub required: bool,
}

/// An action and its observation point. Empty actor and operation inherit from the case.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub operation: String,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub captures: Vec<String>,
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub timeout_ms: u64,
    #[serde(default)]
    pub control: String,
    #[serde(default)]
    pub cleanup: bool,
    #[serde(default)]
    pub checks: Vec<Check>,
}

/// A check belongs to exactly one step. Its ID is unique throughout the family.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    #[serde(default)]
    pub observed: String,
    #[serde(default)]
    pub comparison: String,
    // An explicit JSON null is an expectation. Only omission means unresolved.
    #[serde(
        default,
        deserialize_with = "expected",
        skip_serializing_if = "Option::is_none"
    )]
    pub expected: Option<Value>,
    #[serde(default)]
    pub evidence: String,
    #[serde(default = "required")]
    pub required: bool,
    #[serde(default)]
    pub manual_by: String,
    #[serde(default)]
    pub prohibited: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
}

fn expected<'de, D: Deserializer<'de>>(de: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(de).map(Some)
}

/// Reject duplicate bindings instead of silently overwriting an input or result.
fn named<'de, D, T>(de: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Names<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Names<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique names")
        }
        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, T>()? {
                if values.contains_key(&key) {
                    return Err(de::Error::custom(format!("duplicate name '{key}'")));
                }
                values.insert(key, value);
            }
            Ok(values)
        }
    }

    de.deserialize_map(Names(std::marker::PhantomData))
}

/// A task-oriented grouping. Multiple suites can reference one case.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub schema_version: u32,
    pub id: String,
    pub revision: u32,
    pub title: String,
    pub purpose: String,
    pub boundary: String,
    pub setup: String,
    pub case_ids: Vec<String>,
}

/// A journey that selects individual steps at pinned case revisions.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Procedure {
    pub schema_version: u32,
    pub id: String,
    pub revision: u32,
    pub title: String,
    pub interface: String,
    pub outcome: String,
    #[serde(default)]
    pub replacements: Vec<String>,
    pub setup: String,
    pub cleanup: String,
    pub steps: Vec<ProcedureStep>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProcedureStep {
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub step_id: String,
    pub before: String,
    pub after: String,
    /// Each input name maps to a prior procedure position and captured output, e.g. "1.id".
    #[serde(default, deserialize_with = "named")]
    pub bindings: BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn published_schemas_accept_the_same_examples_and_serialized_defaults() {
        let source: Value = serde_json::from_str(include_str!("rename.json")).unwrap();
        let case = Case::parse(&source.to_string()).unwrap();
        let suite = json!({
            "schema_version":1, "id":"documents", "revision":1, "title":"Documents",
            "purpose":"Rename", "boundary":"API", "setup":"Accounts", "case_ids":["rename"]
        });
        let journey = json!({
            "schema_version":1, "id":"entry", "revision":1, "title":"Start request",
            "interface":"API", "outcome":"Refusal", "setup":"Create a record", "cleanup":"Delete it",
            "steps":[{"case_id":"rename", "revision":3, "variant_id":"viewer",
                      "step_id":"request", "before":"ready", "after":"refused"}]
        });
        let parsed_suite: Suite = serde_json::from_value(suite.clone()).unwrap();
        let procedure: Procedure = serde_json::from_value(journey.clone()).unwrap();
        parsed_suite
            .validate_cases(std::slice::from_ref(&case))
            .unwrap();
        procedure.validate(std::slice::from_ref(&case)).unwrap();
        for (schema, input, serialized) in [
            (CASE_SCHEMA, source, json!(case)),
            (SUITE_SCHEMA, suite, json!(parsed_suite)),
            (PROCEDURE_SCHEMA, journey, json!(procedure)),
        ] {
            let validator =
                jsonschema::validator_for(&serde_json::from_str(schema).unwrap()).unwrap();
            validator.validate(&input).unwrap();
            validator.validate(&serialized).unwrap();
            for invalid in [
                json!({"revision":0}),
                json!({"schema_version":2}),
                json!({"id":"../other"}),
                json!({"accepted":true}),
            ] {
                let mut broken = serialized.clone();
                broken
                    .as_object_mut()
                    .unwrap()
                    .extend(invalid.as_object().unwrap().clone());
                assert!(!validator.is_valid(&broken));
            }
        }
    }

    #[test]
    fn defaults_keep_omission_different_from_null() {
        let mut check: Check = serde_json::from_value(json!({"id":"saved"})).unwrap();
        assert!(check.required);
        assert_eq!(check.expected, None);
        assert!(
            serde_json::to_value(&check)
                .unwrap()
                .get("expected")
                .is_none()
        );
        for expected in [
            Value::Null,
            json!(""),
            json!("null"),
            json!(0),
            json!(false),
        ] {
            check.expected = Some(expected);
            let encoded = serde_json::to_string(&check).unwrap();
            assert_eq!(serde_json::from_str::<Check>(&encoded).unwrap(), check);
        }
    }

    #[test]
    fn reject_duplicate_names_unknown_fields_and_missing_ids() {
        let duplicate = r#"{"id":"one","expected":{"status":200,"status":403}}"#;
        assert!(serde_json::from_str::<Variant>(duplicate).is_err());
        assert!(serde_json::from_str::<Variant>(r#"{"id":"one","input":{}}"#).is_err());
        assert!(serde_json::from_str::<Step>(r#"{"action":"read"}"#).is_err());
        assert!(serde_json::from_str::<Check>(r#"{"id":"a","id":"b"}"#).is_err());
    }
}
