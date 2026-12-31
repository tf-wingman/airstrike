use std::collections::{BTreeMap, btree_map::Entry};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{Case, resolve::reference};

impl Case {
    /// Resolve each referenced rule once against the supplied immutable snapshot.
    /// The reader receives a repository-relative path. Keep the returned copy
    /// in memory. The original description and its version pins remain intact.
    pub fn with_rule_values(&self, mut read: impl FnMut(&str) -> Result<Value>) -> Result<Case> {
        self.validate_draft()?;
        let mut case = self.clone();
        let shared = case
            .steps
            .iter_mut()
            .flat_map(|step| &mut step.checks)
            .filter_map(|check| check.expected.as_mut());
        let rows = case
            .variants
            .iter_mut()
            .flat_map(|row| row.expected.values_mut());
        let mut values = BTreeMap::new();
        for value in shared.chain(rows) {
            let Some(("$rule", id)) = reference(value)? else {
                continue;
            };
            let expected = match values.entry(id.to_owned()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let version = &case.rules[id];
                    let path = format!("fixtures/rules/{id}.json");
                    let rule = read(&path).with_context(|| format!("Cannot read {path}"))?;
                    ensure!(
                        rule["id"] == id && rule["version"] == *version,
                        "Expected {path} to name '{id}' at version '{version}'"
                    );
                    let literal = rule
                        .get("expected")
                        .with_context(|| format!("{path} needs a literal expected value"))?;
                    ensure!(
                        reference(literal)?.is_none(),
                        "{path} must contain a literal. Nested references are unsupported."
                    );
                    entry.insert(literal.clone())
                }
            };
            *value = expected.clone();
        }
        Ok(case)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grouping::tests::{case, procedure};
    use serde_json::json;

    #[test]
    fn resolve_rule_once_for_shared_and_row_checks_preserving_explicit_null_and_pins() {
        let mut source = case();
        let link = json!({"$rule":"absent"});
        source.rules.insert("absent".into(), "v3".into());
        source.steps[3].checks[0].expected = Some(link.clone());
        source.variants[0]
            .expected
            .insert("saved".into(), link.clone());
        let mut paths = vec![];
        let resolved = source
            .with_rule_values(|path| {
                paths.push(path.to_owned());
                Ok(json!({"id":"absent","version":"v3","expected":null}))
            })
            .unwrap();
        assert_eq!(paths, ["fixtures/rules/absent.json"]);
        assert_eq!(source.rules, resolved.rules);
        assert_eq!(source.steps[3].checks[0].expected, Some(link.clone()));
        assert_eq!(source.variants[0].expected["saved"], link);
        let row = resolved.resolve("editor").unwrap();
        assert_eq!(row.steps[2].checks[1].expected, Some(Value::Null));
        assert_eq!(row.steps[3].checks[0].expected, Some(Value::Null));
        assert!(row.unresolved.is_empty());
        assert_eq!(
            resolved.resolve("viewer").unwrap().steps[2].checks[1].expected,
            Some(json!("Draft"))
        );
    }

    #[test]
    fn reject_wrong_identity_missing_values_and_reference_substitution() {
        let mut source = case();
        source.rules.insert("policy".into(), "v1".into());
        source.steps[3].checks[0].expected = Some(json!({"$rule":"policy"}));
        for invalid in [
            json!({"id":"different","version":"v1","expected":404}),
            json!({"id":"policy","version":"v2","expected":404}),
            json!({"id":"policy","version":"v1"}),
            json!({"id":"policy","version":"v1","expected":{"$rule":"policy"}}),
            json!({"id":"policy","version":"v1","expected":{"$output":"target.key"}}),
            json!({"id":"policy","version":"v1","expected":{"$input":"name"}}),
        ] {
            assert!(source.with_rule_values(|_| Ok(invalid.clone())).is_err());
        }
        assert!(
            source
                .with_rule_values(|_| anyhow::bail!("Missing file"))
                .is_err()
        );
        source.steps[3].checks[0].expected = Some(json!({"$rule":"../escape"}));
        assert!(source.with_rule_values(|_| unreachable!()).is_err());
    }

    #[test]
    fn materializing_before_or_after_journey_derivation_gives_the_same_observations() {
        let mut source = case();
        source.rules.insert("reply".into(), "v1".into());
        source.variants[0]
            .expected
            .insert("status".into(), json!({"$rule":"reply"}));
        let read = |_: &str| Ok(json!({"id":"reply","version":"v1","expected":200}));
        let expected = procedure()
            .execution_case(&[source.with_rule_values(read).unwrap()])
            .unwrap();
        let actual = procedure()
            .execution_case(&[source])
            .unwrap()
            .with_rule_values(read)
            .unwrap();
        assert_eq!(expected, actual);
        assert_eq!(actual.steps[1].checks[0].expected, Some(json!(200)));
    }
}
