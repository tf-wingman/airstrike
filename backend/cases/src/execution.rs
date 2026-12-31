//! Compile one journey in memory for the existing writer and runner.
//! The procedure is the only stored description. Its evidence is independent.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::resolve::reference;
use crate::{Case, Mode, Procedure, Variant};

fn scoped(prefix: &str, name: &str) -> String {
    // Keep IDs readable within the 128-byte limit. Reserve the hash form so
    // an explicitly chosen short name cannot alias a long one.
    if prefix.len() + name.len() + 1 > 128 || name.starts_with("sha256.") {
        format!("{prefix}.sha256.{:x}", Sha256::digest(name.as_bytes()))
    } else {
        format!("{prefix}.{name}")
    }
}

fn merge_pins(
    merged: &mut BTreeMap<String, String>,
    source: &BTreeMap<String, String>,
) -> Result<()> {
    for (key, version) in source {
        if let Some(previous) = merged.insert(key.clone(), version.clone()) {
            ensure!(previous == *version, "conflicting versions for '{key}'");
        }
    }
    Ok(())
}

impl Procedure {
    /// Stable, reserved execution identity. The revision is the procedure revision.
    pub fn execution_id(&self) -> String {
        scoped("journey", &self.id)
    }

    /// Produce one runnable workflow, with only selected steps and checks.
    /// Never save it in cases/ or credit its observations to the source cases.
    pub fn execution_case(&self, cases: &[Case]) -> Result<Case> {
        let actions = self.resolve(cases)?;
        let sources: BTreeMap<_, _> = cases.iter().map(|c| ((&c.id, c.revision), c)).collect();
        let first = &actions[0];
        let first_case = sources[&(&first.source.case_id, first.source.revision)];
        let mut workflow = Case {
            schema_version: self.schema_version,
            id: self.execution_id(),
            revision: self.revision,
            title: self.title.clone(),
            suite_id: first_case.suite_id.clone(),
            // Reusing actions proves no complete source obligation.
            obligation_ids: vec![],
            guarantee: self.outcome.clone(),
            basis: format!("Procedure {} revision {}", self.id, self.revision),
            risk: String::new(),
            failure_check: String::new(),
            open_questions: vec![],
            actor: first.step.actor.clone(),
            operation: self.title.clone(),
            boundary: self.interface.clone(),
            real_components: vec![],
            replacements: self.replacements.clone(),
            exclusions: vec![],
            method: "workflow".into(),
            method_version: airstrike_methods::VERSION,
            implementation: "manual".into(),
            implementation_version: airstrike_methods::VERSION,
            parameters: BTreeMap::new(),
            setup: self.setup.clone(),
            prerequisites: vec![],
            resources: vec![],
            fixtures: BTreeMap::new(),
            rules: BTreeMap::new(),
            variants: vec![],
            steps: vec![],
            cleanup: self.cleanup.clone(),
        };
        let mut inputs = BTreeMap::from([("journey".into(), serde_json::to_value(self)?)]);
        let mut seen = BTreeSet::new();
        let mut context = vec![];
        for (index, action) in actions.into_iter().enumerate() {
            let position = (index + 1).to_string();
            let link = &action.source;
            let case = sources[&(&link.case_id, link.revision)];
            let variant = case
                .variants
                .iter()
                .find(|v| v.id == link.variant_id)
                .context("missing source variant")?;
            ensure!(
                !case.id.starts_with("journey."),
                "a journey cannot be a source case"
            );
            ensure!(
                action.unresolved.is_empty(),
                "step {position} has unresolved checks {:?}",
                action.unresolved
            );
            ensure!(
                !case.implementation.is_empty()
                    && !action.step.actor.trim().is_empty()
                    && !action.step.operation.trim().is_empty(),
                "step {position} needs an implementation, actor and operation"
            );

            if seen.insert((&case.id, case.revision, &variant.id)) {
                if workflow.implementation == "manual" {
                    workflow.implementation.clone_from(&case.implementation);
                }
                for (all, items) in [
                    (&mut workflow.prerequisites, &case.prerequisites),
                    (&mut workflow.resources, &case.resources),
                    (&mut workflow.real_components, &case.real_components),
                    (&mut workflow.replacements, &case.replacements),
                ] {
                    for item in items {
                        if !all.contains(item) {
                            all.push(item.clone());
                        }
                    }
                }
                merge_pins(&mut workflow.fixtures, &case.fixtures)?;
                merge_pins(&mut workflow.rules, &case.rules)?;
                // Another source can explicitly check what this one excludes.
                context.push(json!({
                    "case_id":case.id, "revision":case.revision, "variant_id":variant.id,
                    "obligation_ids":case.obligation_ids, "boundary":case.boundary,
                    "exclusions":case.exclusions,
                    "method":case.method, "method_version":case.method_version,
                    "implementation":case.implementation, "implementation_version":case.implementation_version,
                    "parameters":case.parameters, "case_setup":case.setup, "variant_setup":variant.setup
                }));
            }

            let mut step = action.step;
            for (name, value) in action.inputs {
                inputs.insert(scoped(&position, &name), value);
            }
            for input in &mut step.inputs {
                *input = scoped(&position, input);
            }
            // Output references already use numeric procedure positions. Preserve
            // a literal input (including a reference-shaped object) as an input.
            for check in &mut step.checks {
                let original = case
                    .checks()
                    .find(|c| c.id == check.id)
                    .context("missing source check")?;
                if let Some(value) = original
                    .expected
                    .as_ref()
                    .or_else(|| variant.expected.get(&check.id))
                    && let Some(("$input", name)) = reference(value)?
                    && !action.bindings.contains_key(name)
                {
                    check.expected = Some(json!({"$input":scoped(&position, name)}));
                }
                check.id = scoped(&position, &check.id);
            }
            step.id = position;
            workflow.steps.push(step);
        }
        inputs.insert("journey_sources".into(), json!(context));
        workflow.variants.push(Variant {
            id: "default".into(),
            inputs,
            expected: BTreeMap::new(),
            setup: String::new(),
            required: true,
        });
        workflow.validate(Mode::Implement)?;
        Ok(workflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grouping::tests::{case, procedure};

    #[test]
    fn execute_one_pinned_workflow_without_credit_for_its_sources() {
        let plan = procedure();
        let mut source = case();
        source.resources.push("test-db".into());
        source.prerequisites.push("local-server".into());
        source.fixtures.insert("record".into(), "v2".into());
        source.steps[1].timeout_ms = 500;
        source.steps[1].after = "Reply received".into();
        source.setup = "Seed with the exact UTF-8 text Draft\n".into();
        source.variants[0].setup = "Grant edit access.".into();
        let mut current = source.clone();
        current.revision += 1;
        current.setup = "Use a different document.".into();
        current.variants[0]
            .expected
            .insert("status".into(), json!(202));

        let run = plan.execution_case(&[current, source.clone()]).unwrap();
        assert_eq!(
            run,
            plan.execution_case(std::slice::from_ref(&source)).unwrap()
        );
        assert_eq!(run.id, "journey.rename-and-read");
        assert_eq!(run.revision, plan.revision);
        assert_eq!(run.method, "workflow");
        assert!(run.obligation_ids.is_empty());
        assert!(run.validate(Mode::Accept).is_err());
        assert_eq!(run.setup, plan.setup);
        assert_eq!(run.cleanup, plan.cleanup);
        assert_eq!(run.resources, source.resources);
        assert_eq!(run.prerequisites, source.prerequisites);
        assert_eq!(run.fixtures, source.fixtures);

        let row = run.resolve("default").unwrap();
        assert_eq!(row.variant.inputs["journey"], json!(plan));
        let context = &row.variant.inputs["journey_sources"][0];
        assert_eq!(context["revision"], 3);
        assert_eq!(context["case_setup"], source.setup);
        assert_eq!(context["variant_setup"], source.variants[0].setup);
        assert_eq!(row.steps.len(), 3);
        assert_eq!(row.steps[1].id, "2");
        assert_eq!(row.steps[1].after, "Reply received");
        assert_eq!(row.steps[1].timeout_ms, 500);
        assert_eq!(row.steps[1].inputs, ["2.role", "2.name"]);
        assert_eq!(row.steps[1].checks[0].id, "2.status");
        assert_eq!(row.steps[1].checks[0].expected, Some(json!(200)));
        assert_eq!(
            row.steps[2].checks[0].expected,
            Some(json!({"$output":"1.key"}))
        );
        assert_eq!(row.steps[2].checks[1].evidence, "Returned name");
        assert_eq!(row.steps[2].checks[1].expected, Some(json!("Final")));
        assert_eq!(run.checks().count(), 3);
    }

    #[test]
    fn exclusions_only_apply_to_their_own_source_in_a_journey() {
        let mut lookup = case();
        lookup.id = "lookup".into();
        lookup.exclusions.push("Submitting the rename".into());
        let mut rename = case();
        rename.exclusions.push("Reading the saved name".into());
        let mut plan = procedure();
        plan.steps[0].case_id = lookup.id.clone();
        plan.steps[2].case_id = lookup.id.clone();

        let run = plan.execution_case(&[lookup, rename]).unwrap();
        assert!(run.exclusions.is_empty());
        let sources = &run.variants[0].inputs["journey_sources"];
        assert_eq!(sources[0]["case_id"], "lookup");
        assert_eq!(sources[0]["exclusions"], json!(["Submitting the rename"]));
        assert_eq!(sources[1]["case_id"], "rename");
        assert_eq!(sources[1]["exclusions"], json!(["Reading the saved name"]));
        assert_eq!(run.steps[1].checks[0].id, "2.status");
        assert_eq!(run.steps[2].checks[1].id, "3.saved");
    }

    #[test]
    fn preserve_binding_provenance_even_if_the_literal_looks_like_a_capture() {
        let mut source = case();
        let mut plan = procedure();
        let literal = json!({"$output":"unrelated.value"});
        source.variants[0]
            .inputs
            .insert("name".into(), literal.clone());
        let run = plan.execution_case(std::slice::from_ref(&source)).unwrap();
        assert_eq!(
            run.steps[2].checks[1].expected,
            Some(json!({"$input":"3.name"}))
        );
        assert_eq!(
            run.resolve("default").unwrap().steps[2].checks[1].expected,
            Some(literal)
        );
        plan.steps[1].bindings.insert("name".into(), "1.key".into());
        let run = plan.execution_case(&[source]).unwrap();
        let binding = json!({"$output":"1.key"});
        assert_eq!(run.variants[0].inputs["2.name"], binding);
        assert_eq!(run.steps[2].checks[1].expected, Some(binding));
    }

    #[test]
    fn conflict_or_unresolved_selected_check_is_an_explicit_error() {
        let mut source = case();
        let mut other = case();
        other.id = "review".into();
        other.implementation = "cli".into();
        source.rules.insert("policy".into(), "1".into());
        other.rules.insert("policy".into(), "2".into());
        let mut plan = procedure();
        plan.steps[1].case_id = other.id.clone();
        let error = plan
            .execution_case(&[source.clone(), other.clone()])
            .unwrap_err();
        assert!(error.to_string().contains("conflicting versions"));
        other.rules = source.rules.clone();
        other.variants[0].expected.remove("status");
        assert!(plan.execution_case(&[source, other]).is_err());
    }

    #[test]
    fn repeated_steps_keep_checks_distinct_and_identifiers_fit_the_runner() {
        let mut source = case();
        let mut plan = procedure();
        plan.id = "j".repeat(128);
        let long = "a".repeat(128);
        source.steps[1].checks[0].id = long.clone();
        for variant in &mut source.variants {
            let status = variant.expected.remove("status").unwrap();
            variant.expected.insert(long.clone(), status);
        }
        let mut repeat = plan.steps[1].clone();
        repeat.before = repeat.after.clone();
        plan.steps.insert(2, repeat);
        let run = plan.execution_case(&[source]).unwrap();
        assert!(run.id.starts_with("journey.sha256."));
        assert_ne!(run.steps[1].checks[0].id, run.steps[2].checks[0].id);
        assert!(run.checks().all(|check| check.id.len() <= 128));
    }
}
