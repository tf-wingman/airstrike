//! Check the structure and references of working definitions.

mod agents;
mod cases;
mod dependencies;
mod filters;
mod inventory;
mod matchers;
mod matrices;
mod tasks;
pub use filters::validate_filters;
pub use matchers::validate_matcher;
pub(crate) use tasks::endpoint;
pub use tasks::{step_output_allowed, validate_task};

use std::collections::{BTreeMap, BTreeSet};

use airstrike_model::{Definition, Expectation, Labels, definition_limits as limits};
use regex::{Regex, RegexBuilder};

/// Validate a working revision without requiring online workers or providers.
/// Program content and activation are checked by `programs::validate_programs`.
pub fn validate(definition: &Definition) -> Result<(), String> {
    let encoded = serde_json::to_string(definition).map_err(|_| "Could not encode definition")?;
    if encoded.len() > 4 * 1024 * 1024 {
        return Err("A definition can contain at most 4 MiB of compact JSON".into());
    }
    // PostgreSQL jsonb rejects U+0000, even in nested object keys. Ignore
    // escaped pairs of backslashes so literals such as a regex stay intact.
    if encoded.split(r"\\").any(|s| s.contains(r"\u0000")) {
        return Err("Definitions cannot contain NUL characters".into());
    }
    let actions = index("operation", &definition.actions, limits::ACTIONS, |v| {
        &v.key
    })?;
    let behaviors = index(
        "expected behavior",
        &definition.behaviors,
        limits::BEHAVIORS,
        |v| &v.key,
    )?;
    let cases = index("case", &definition.cases, limits::CASES, |v| &v.key)?;
    dependencies::check(&cases)?;
    inventory::check(definition)?;
    agents::check(definition)?;
    index("campaign", &definition.campaigns, limits::CAMPAIGNS, |v| {
        &v.key
    })?;
    index(
        "exclusion",
        &definition.exclusions,
        limits::EXCLUSIONS,
        |v| &v.key,
    )?;
    if definition.programs.len() > limits::PROGRAMS {
        return Err(format!(
            "At most {} Programs are supported per Target",
            limits::PROGRAMS
        ));
    }
    let domains = filters::Domains::new(&definition.dimensions)?;
    matrices::check(&definition.matrices, &domains, &actions, &behaviors)?;
    // Check placeholder names and grammar without enumerating the matrix.
    // The planner rechecks expansion with the actual values at selection.
    let sample: Labels = definition
        .dimensions
        .iter()
        .map(|d| (d.key.clone(), "1".into()))
        .collect();
    for case in &definition.cases {
        domains
            .check(&case.when)
            .and_then(|_| cases::check(case, &actions, &behaviors))
            .map_err(|e| format!("{e} in case '{}'", case.key))?;
        for step in &case.steps {
            let result = if let airstrike_model::Task::CommandMap { routes } = &step.task {
                // A synthetic placeholder value is not a product variant.
                // Check filters now, then resolve each selected assignment.
                validate_task(&step.task).and_then(|_| {
                    routes
                        .iter()
                        .try_for_each(|route| domains.check(&route.when))
                })
            } else {
                crate::planner::expand(&step.task, &sample)
                    .and_then(|expanded| validate_task(&expanded))
            };
            result.map_err(|e| format!("{e} at step '{}' in case '{}'", step.key, case.key))?;
        }
    }
    let mut patterns = BTreeSet::new();
    for behavior in &definition.behaviors {
        if !actions.contains_key(behavior.action.as_str()) {
            return Err(format!(
                "Unknown operation in expected behavior '{}'",
                behavior.key
            ));
        }
        domains
            .check(&behavior.when)
            .map_err(|e| format!("{e} in expected behavior '{}'", behavior.key))?;
        if matches!(
            behavior.expectation,
            Expectation::Allow | Expectation::Refuse
        ) {
            matchers::check(&behavior.check, &sample, &mut patterns)
                .map_err(|e| format!("{e} in expected behavior '{}'", behavior.key))?;
        }
    }
    for campaign in &definition.campaigns {
        domains
            .check(&campaign.when)
            .and_then(|_| references("case", &campaign.cases, &cases))
            .and_then(|_| references("expected behavior", &campaign.behaviors, &behaviors))
            .map_err(|e| format!("{e} in campaign '{}'", campaign.key))?;
    }
    for exclusion in &definition.exclusions {
        if exclusion.reason.trim().is_empty() {
            return Err(format!("Exclusion '{}' needs a reason", exclusion.key));
        }
        domains
            .check(&exclusion.when)
            .map_err(|e| format!("{e} in exclusion '{}'", exclusion.key))?;
    }
    Ok(())
}

fn index<'a, T>(
    kind: &str,
    items: &'a [T],
    limit: usize,
    key: impl Fn(&T) -> &str,
) -> Result<BTreeMap<&'a str, &'a T>, String> {
    if items.len() > limit {
        return Err(format!("At most {limit} {kind} records are supported"));
    }
    let mut result = BTreeMap::new();
    for (pos, item) in items.iter().enumerate() {
        let id = key(item);
        if !valid_key(id) {
            return Err(format!("Invalid {kind} key at position {}", pos + 1));
        }
        if result.insert(id, item).is_some() {
            return Err(format!("Duplicate {kind} key '{id}'"));
        }
    }
    Ok(result)
}

fn references<T>(kind: &str, keys: &[String], known: &BTreeMap<&str, T>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !valid_key(key) {
            return Err(format!("Invalid {kind} reference"));
        }
        if !known.contains_key(key.as_str()) {
            return Err(format!("Unknown {kind} '{key}'"));
        }
        if !seen.insert(key) {
            return Err(format!("Duplicate {kind} reference '{key}'"));
        }
    }
    Ok(())
}

/// Local keys are stable identifiers, separate from display names.
pub fn valid_key(key: &str) -> bool {
    key.len() <= 64
        && key
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Use the same compiler and complexity limits for authoring and replay.
/// Regex diagnostics can contain the complete input, so avoid echoing them.
pub fn pattern(value: &str) -> Result<Regex, String> {
    if value.len() > 8192 {
        return Err("Regular expressions may contain at most 8192 bytes".into());
    }
    RegexBuilder::new(value)
        .size_limit(1 << 20)
        .build()
        .map_err(|_| "Invalid or overly complex regular expression".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Action, Behavior, Campaign, Exclusion};

    #[test]
    fn published_definitions_compile_to_the_documented_plans() {
        use airstrike_model::{LaunchScope, TargetDetail};

        let guide = include_str!("../../../docs/definitions.md");
        let mut previews = Vec::new();
        let mut selected_roles = Vec::new();
        for block in guide.split("```json\n").skip(1) {
            let (json, _) = block.split_once("\n```").expect("closed JSON example");
            // The viewer table is a fragment of the linked document tour.
            // Check it with its real dimensions, actions and other table.
            let d: Definition = if let Ok(matrix) =
                serde_json::from_str::<airstrike_model::SpecMatrix>(json)
            {
                let mut tour: Definition =
                    serde_json::from_str(include_str!("../../../examples/document-checks.json"))
                        .unwrap();
                assert_eq!(matrix.key, "viewer-protection");
                tour.matrices.push(matrix);
                tour
            } else {
                serde_json::from_str(json).unwrap()
            };
            validate(&d).unwrap();
            crate::programs::validate_programs(&d).unwrap();
            let detail = TargetDetail {
                definition: d,
                ..Default::default()
            };
            let plan = crate::planner::compile(&detail, &LaunchScope::default()).unwrap();
            assert!(!plan.truncated && plan.assignments.iter().all(|a| a.blocked.is_empty()));
            previews.push((plan.assignments.len(), plan.obligations.len()));
            if detail
                .definition
                .campaigns
                .iter()
                .any(|c| c.key == "viewer")
            {
                let scope = LaunchScope {
                    campaign: "viewer".into(),
                    ..Default::default()
                };
                let narrowed = crate::planner::compile(&detail, &scope).unwrap();
                assert_eq!(narrowed.assignments.len(), 1);
                selected_roles.push(narrowed.assignments[0].config["role"].clone());
            }
        }
        assert_eq!(previews, [(2, 2), (2, 5), (1, 2), (1, 1)]);
        assert_eq!(selected_roles, ["viewer", "viewer"]);
    }

    #[test]
    fn allow_unimplemented_promises_but_reject_dangling_links() {
        let mut d = Definition::default();
        d.behaviors.push(Behavior {
            key: "response".into(),
            action: "save".into(),
            expectation: Expectation::Unspecified,
            ..Default::default()
        });
        assert!(validate(&d).unwrap_err().contains("Unknown operation"));
        d.actions.push(Action {
            key: "save".into(),
            ..Default::default()
        });
        d.campaigns.push(Campaign {
            key: "smoke".into(),
            behaviors: vec!["response".into()],
            ..Default::default()
        });
        validate(&d).unwrap();
        d.campaigns[0].cases.push("absent".into());
        assert!(validate(&d).unwrap_err().contains("Unknown case"));
        d.campaigns[0].cases.clear();
        d.behaviors.clear();
        assert!(
            validate(&d)
                .unwrap_err()
                .contains("Unknown expected behavior")
        );
    }

    #[test]
    fn uniqueness_is_local_to_each_collection() {
        let mut d = Definition::default();
        validate(&d).unwrap();
        d.actions.push(Action {
            key: "save".into(),
            ..Default::default()
        });
        d.campaigns.push(Campaign {
            key: "save".into(),
            ..Default::default()
        });
        validate(&d).unwrap();
        d.actions.push(d.actions[0].clone());
        assert_eq!(validate(&d).unwrap_err(), "Duplicate operation key 'save'");
    }

    #[test]
    fn validate_the_storage_boundary_and_require_exclusion_reasons() {
        let mut d = Definition::default();
        d.exclusions.push(Exclusion {
            key: "unsupported".into(),
            ..Default::default()
        });
        assert!(validate(&d).unwrap_err().contains("reason"));
        d.exclusions[0].reason = r"literal \u0000".into();
        validate(&d).unwrap();
        d.exclusions[0].reason = "actual \0".into();
        assert!(validate(&d).unwrap_err().contains("NUL"));
        d.exclusions[0].reason = "x".repeat(4 * 1024 * 1024);
        assert!(validate(&d).unwrap_err().contains("4 MiB"));
    }

    #[test]
    fn allow_only_bounded_ascii_identifiers() {
        for key in ["0", "Editor-save.v1_2", &"a".repeat(64)] {
            assert!(valid_key(key));
        }
        for key in [
            "",
            "_a",
            "../next",
            "a/b",
            "a\n",
            "a b",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!valid_key(key));
        }
    }

    #[test]
    fn bound_regex_compilation_without_echoing_inputs() {
        assert!(pattern("^HTTP [0-9]{3}$").unwrap().is_match("HTTP 201"));
        assert!(!pattern("(private").unwrap_err().contains("private"));
        assert!(pattern(&"a".repeat(8193)).is_err());
        assert!(pattern(r"\w{10000}").is_err());
    }
}
