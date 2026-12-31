use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Case, Check, Step, Variant};

/// Give the reviewer and the writer these same steps alongside the source case.
/// Captures are runtime references. Input values are resolved exactly once.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct ResolvedCase {
    pub case_id: String,
    pub revision: u32,
    pub variant: Variant,
    pub steps: Vec<Step>,
    pub unresolved: Vec<String>,
}

pub(crate) fn id(name: &str) -> Result<()> {
    ensure!(
        name.len() <= 128
            && name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)),
        "invalid ID '{name}'"
    );
    Ok(())
}

pub(crate) fn unique<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for name in names {
        id(name)?;
        ensure!(seen.insert(name), "duplicate ID '{name}'");
    }
    Ok(())
}

pub(crate) fn header(schema: u32, name: &str, revision: u32, title: &str) -> Result<()> {
    ensure!(schema == 1, "unsupported schema version {schema}");
    id(name)?;
    ensure!(revision > 0, "revision must be positive");
    ensure!(!title.trim().is_empty(), "title is empty");
    Ok(())
}

// Only a top-level reference has special meaning. JSON input objects are data,
// even when they contain another reference-looking object.
pub(crate) fn reference(value: &Value) -> Result<Option<(&str, &str)>> {
    if let Some(fields) = value.as_object() {
        for key in ["$input", "$output", "$rule"] {
            if let Some(name) = fields.get(key) {
                ensure!(fields.len() == 1, "{key} cannot have sibling keys");
                let name = name.as_str().context("reference must name an ID")?;
                ensure!(!name.is_empty(), "empty {key} reference");
                return Ok(Some((key, name)));
            }
        }
    }
    Ok(None)
}

impl Case {
    /// Read a draft. Reject malformed links even if the design is incomplete.
    pub fn parse(json: &str) -> Result<Self> {
        let case: Case = serde_json::from_str(json)?;
        case.validate_draft()?;
        Ok(case)
    }

    /// Checks in step order, including cleanup and manual observations.
    pub fn checks(&self) -> impl Iterator<Item = &Check> {
        self.steps.iter().flat_map(|step| &step.checks)
    }

    pub(crate) fn validate_draft(&self) -> Result<()> {
        header(self.schema_version, &self.id, self.revision, &self.title)?;
        id(&self.suite_id).context("suite_id")?;
        unique(self.obligation_ids.iter().map(String::as_str)).context("obligation_ids")?;
        unique(self.steps.iter().map(|s| s.id.as_str())).context("steps")?;
        unique(self.checks().map(|c| c.id.as_str())).context("checks")?;
        unique(self.variants.iter().map(|v| v.id.as_str())).context("variants")?;
        ensure!(
            self.method_version == airstrike_methods::VERSION
                && self.implementation_version == airstrike_methods::VERSION,
            "unsupported method or implementation version"
        );
        ensure!(
            self.method.is_empty() || airstrike_methods::method(&self.method).is_some(),
            "unknown testing method '{}'",
            self.method
        );
        ensure!(
            self.implementation.is_empty()
                || airstrike_methods::implementation(&self.implementation).is_some(),
            "unknown implementation '{}'",
            self.implementation
        );
        for (field, notes) in [
            ("open_questions", &self.open_questions),
            ("real_components", &self.real_components),
            ("replacements", &self.replacements),
            ("exclusions", &self.exclusions),
            ("prerequisites", &self.prerequisites),
            ("resources", &self.resources),
        ] {
            ensure!(
                notes.iter().all(|n| !n.trim().is_empty()),
                "blank entry in {field}"
            );
        }
        for (key, pin) in self.fixtures.iter().chain(&self.rules) {
            id(key).context("fixture or rule")?;
            ensure!(!pin.trim().is_empty(), "missing version for '{key}'");
        }
        let checks: BTreeSet<_> = self.checks().map(|c| &c.id).collect();
        ensure!(
            self.failure_check.is_empty() || checks.contains(&self.failure_check),
            "unknown failure check '{}'",
            self.failure_check
        );
        for variant in &self.variants {
            for input in variant.inputs.keys() {
                id(input).with_context(|| format!("variant '{}' input", variant.id))?;
            }
            for key in variant.expected.keys() {
                ensure!(
                    checks.contains(key),
                    "variant '{}' names unknown check '{key}'",
                    variant.id
                );
            }
        }
        self.validate_steps()
    }

    fn validate_steps(&self) -> Result<()> {
        let mut earlier = BTreeSet::new();
        for step in &self.steps {
            let at = || format!("step '{}'", step.id);
            unique(step.inputs.iter().map(String::as_str)).with_context(at)?;
            unique(step.captures.iter().map(String::as_str)).with_context(at)?;
            ensure!(
                matches!(step.control.as_str(), "" | "pause" | "resume"),
                "step '{}' has unknown control '{}'",
                step.id,
                step.control
            );
            for input in &step.inputs {
                for variant in &self.variants {
                    ensure!(
                        variant.inputs.contains_key(input),
                        "step '{}' needs input '{input}' in variant '{}'",
                        step.id,
                        variant.id
                    );
                }
            }
            for check in &step.checks {
                ensure!(
                    check.tolerance.is_none_or(|v| v.is_finite() && v >= 0.0),
                    "check '{}' has invalid tolerance",
                    check.id
                );
                if let Some(value) = &check.expected {
                    self.validate_value(value, &earlier, &self.variants)
                        .with_context(|| format!("check '{}'", check.id))?;
                }
                for variant in &self.variants {
                    if let Some(value) = variant.expected.get(&check.id) {
                        ensure!(
                            check.expected.is_none(),
                            "variant '{}' overrides shared check '{}'",
                            variant.id,
                            check.id
                        );
                        self.validate_value(value, &earlier, std::slice::from_ref(variant))
                            .with_context(|| {
                                format!("variant '{}', check '{}'", variant.id, check.id)
                            })?;
                    }
                }
            }
            // A check cannot use its own observation as its expected result.
            for capture in &step.captures {
                let output = format!("{}.{capture}", step.id);
                ensure!(
                    earlier.insert(output.clone()),
                    "ambiguous output '{output}'"
                );
            }
        }
        Ok(())
    }

    fn validate_value(
        &self,
        value: &Value,
        earlier: &BTreeSet<String>,
        variants: &[Variant],
    ) -> Result<()> {
        match reference(value)? {
            Some(("$input", key)) => {
                id(key)?;
                for variant in variants {
                    ensure!(
                        variant.inputs.contains_key(key),
                        "unbound input '{key}' in '{}'",
                        variant.id
                    );
                }
            }
            Some(("$output", key)) => ensure!(earlier.contains(key), "no earlier output '{key}'"),
            Some(("$rule", key)) => {
                ensure!(self.rules.contains_key(key), "unversioned rule '{key}'")
            }
            _ => {}
        }
        Ok(())
    }

    /// Resolve a single selected row without consulting UI filters or row positions.
    pub fn resolve(&self, variant_id: &str) -> Result<ResolvedCase> {
        self.validate_draft()?;
        let variant = self
            .variants
            .iter()
            .find(|v| v.id == variant_id)
            .with_context(|| format!("unknown variant '{variant_id}'"))?;
        self.resolve_row(variant)
    }

    /// Validate once when preparing a whole family for a writer.
    pub fn resolve_all(&self) -> Result<Vec<ResolvedCase>> {
        self.validate_draft()?;
        self.variants.iter().map(|v| self.resolve_row(v)).collect()
    }

    fn resolve_row(&self, variant: &Variant) -> Result<ResolvedCase> {
        let mut steps = self.steps.clone();
        let mut unresolved = Vec::new();
        let manual_only = self.manual_only();
        for step in &mut steps {
            if step.actor.trim().is_empty() {
                step.actor.clone_from(&self.actor);
            }
            if step.operation.trim().is_empty() {
                step.operation.clone_from(&self.operation);
            }
            for check in &mut step.checks {
                if check.expected.is_none() {
                    check.expected = variant.expected.get(&check.id).cloned();
                }
                // Inspect the reference before resolving an input. A literal
                // input may itself be shaped like an output reference.
                let needs_capture = manual_only
                    && check
                        .expected
                        .as_ref()
                        .is_some_and(|v| v.get("$output").is_some());
                if let Some(value) = &check.expected
                    && let Some(("$input", name)) = reference(value)?
                {
                    check.expected = Some(variant.inputs[name].clone());
                }
                if needs_capture
                    || check.expected.is_none()
                    || !check
                        .missing_fields(self.implementation == "manual")
                        .is_empty()
                {
                    unresolved.push(check.id.clone());
                }
            }
        }
        Ok(ResolvedCase {
            case_id: self.id.clone(),
            revision: self.revision,
            variant: variant.clone(),
            steps,
            unresolved,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> Case {
        Case::parse(include_str!("rename.json")).unwrap()
    }

    #[test]
    fn resolve_keeps_every_checkpoint_and_unfiltered_variant_identity() {
        let case = example();
        let rows = case.resolve_all().unwrap();
        assert_eq!(rows[1], case.resolve("viewer").unwrap());
        assert_eq!(rows[1].revision, 3);
        assert_eq!(rows[1].steps[1].actor, "Member");
        assert_eq!(rows[1].steps[1].operation, "rename");
        assert_eq!(rows[1].steps[1].checks[0].expected, Some(json!(403)));
        assert_eq!(rows[1].steps[2].actor, "Owner");
        assert_eq!(
            rows[1].steps[2].checks[0].expected,
            Some(json!({"$output":"target.key"}))
        );
        assert_eq!(rows[1].steps[2].checks[1].expected, Some(json!("Draft")));
        assert_eq!(rows[0].steps[2].checks[1].expected, Some(json!("Final")));
        assert_eq!(rows[0].steps[3].checks[0].expected, Some(json!(404)));
        assert_eq!(case.checks().count(), 4);
        assert_eq!(case, example());
        assert!(case.resolve("absent").is_err());
    }

    #[test]
    fn preserve_hidden_input_states_and_unresolved_expectations() {
        let mut case = example();
        case.variants[1].inputs.insert("limit".into(), Value::Null);
        case.variants[1]
            .expected
            .insert("saved".into(), json!({"$input":"limit"}));
        case.variants[0].expected.remove("saved");
        let rows = case.resolve_all().unwrap();
        assert!(!rows[0].variant.inputs.contains_key("limit"));
        assert_eq!(rows[0].unresolved, ["saved"]);
        assert_eq!(rows[1].variant.inputs["limit"], Value::Null);
        assert_eq!(rows[1].steps[2].checks[1].expected, Some(Value::Null));
        assert!(rows[1].unresolved.is_empty());
    }

    #[test]
    fn reject_malformed_references_collisions_and_unbound_ids() {
        let mut invalid = vec![];
        for reference in [
            json!({"$input":"missing"}),
            json!({"$input":42}),
            json!({"$input":"name","other":1}),
            json!({"$rule":"missing"}),
            json!({"$output":"request.reply"}),
            json!({"$output":"later.key"}),
        ] {
            let mut case = example();
            case.steps[1].captures.push("reply".into());
            case.steps[1].checks[0].expected = Some(reference);
            for v in &mut case.variants {
                v.expected.remove("status");
            }
            invalid.push(case);
        }
        let mut case = example();
        case.variants[1].expected.insert("gone".into(), json!(200));
        invalid.push(case);
        let mut case = example();
        case.steps[1].checks[0].id = "saved".into();
        invalid.push(case);
        let mut case = example();
        case.variants[1].inputs.remove("role");
        invalid.push(case);
        let mut case = example();
        case.variants[1].id = "editor".into();
        invalid.push(case);
        let mut case = example();
        case.id = "../other".into();
        invalid.push(case);
        for case in invalid {
            assert!(case.resolve_all().is_err());
        }
    }

    #[test]
    fn a_reference_rule_needs_a_pin() {
        let mut case = example();
        case.steps[3].checks[0].expected = Some(json!({"$rule":"removed"}));
        case.rules.insert("removed".into(), String::new());
        assert!(case.resolve("editor").is_err());
        case.rules.insert("removed".into(), "v2".into());
        let resolved = case.resolve("editor").unwrap();
        assert_eq!(
            resolved.steps[3].checks[0].expected,
            Some(json!({"$rule":"removed"}))
        );
    }
}
