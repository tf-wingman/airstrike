use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::readiness::control_gaps;
use crate::resolve::{header, id, reference, unique};
use crate::{Case, Procedure, ProcedureStep, Step, Suite};

impl Suite {
    /// An empty suite can receive its first case later.
    pub fn validate(&self) -> Result<()> {
        header(self.schema_version, &self.id, self.revision, &self.title)?;
        for (name, field) in [
            ("purpose", &self.purpose),
            ("boundary", &self.boundary),
            ("setup", &self.setup),
        ] {
            ensure!(!field.trim().is_empty(), "suite needs {name}");
        }
        unique(self.case_ids.iter().map(String::as_str)).context("case_ids")
    }

    /// Resolve references in a snapshot. A case may belong to other suites too.
    pub fn validate_cases(&self, cases: &[Case]) -> Result<()> {
        self.validate()?;
        for name in &self.case_ids {
            let mut matches = cases.iter().filter(|case| case.id == *name);
            ensure!(matches.next().is_some(), "missing case '{name}'");
            ensure!(matches.next().is_none(), "ambiguous case '{name}'");
        }
        Ok(())
    }
}

/// Only the selected step's checks belong to this position in the journey.
/// Output tokens use one-based procedure positions, e.g. `1.key`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct ProcedureAction {
    pub source: ProcedureStep,
    pub step: Step,
    pub inputs: BTreeMap<String, Value>,
    /// Active input-to-capture links, including bindings from earlier steps.
    pub bindings: BTreeMap<String, String>,
    pub unresolved: Vec<String>,
}

impl Procedure {
    /// Require an exact source revision for every link and a continuous state sequence.
    pub fn validate(&self, cases: &[Case]) -> Result<()> {
        self.resolve(cases).map(|_| ())
    }

    /// Resolve the same actions for review and the writer. The procedure owns
    /// shared setup and final cleanup even when a source case has its own cleanup.
    pub fn resolve(&self, cases: &[Case]) -> Result<Vec<ProcedureAction>> {
        header(self.schema_version, &self.id, self.revision, &self.title)?;
        for (name, field) in [
            ("interface", &self.interface),
            ("outcome", &self.outcome),
            ("setup", &self.setup),
            ("cleanup", &self.cleanup),
        ] {
            ensure!(!field.trim().is_empty(), "procedure needs {name}");
        }
        ensure!(
            self.replacements.iter().all(|r| !r.trim().is_empty()),
            "blank replacement"
        );
        ensure!(!self.steps.is_empty(), "procedure has no steps");

        let mut sources = BTreeMap::new();
        for case in cases {
            let key = (&case.id, case.revision);
            ensure!(
                sources.insert(key, case).is_none(),
                "ambiguous case revision {key:?}"
            );
        }
        let mut actions = Vec::new();
        let mut outputs = Vec::new();
        let mut bound = BTreeMap::new();
        for (index, link) in self.steps.iter().enumerate() {
            let position = index + 1;
            ensure!(
                !link.before.trim().is_empty() && !link.after.trim().is_empty(),
                "step {position} needs a starting and ending state"
            );
            if index > 0 {
                ensure!(
                    self.steps[index - 1].after == link.before,
                    "the previous step does not supply state '{}' for step {position}",
                    link.before
                );
            }
            let case = sources
                .get(&(&link.case_id, link.revision))
                .with_context(|| {
                    format!("missing case '{}' revision {}", link.case_id, link.revision)
                })?;
            let row = (&link.case_id, link.revision, &link.variant_id);
            let action = link
                .action(case, &outputs, bound.get(&row))
                .with_context(|| format!("procedure step {position}"))?;
            // A selected cleanup ends the current shared fixture. Any later use
            // needs a new capture, even when the old and new states have the same name.
            if action.step.cleanup {
                outputs.clear();
                bound.clear();
            } else {
                bound.insert(row, action.bindings.clone());
            }
            for capture in &action.step.captures {
                let key = (
                    link.case_id.as_str(),
                    link.revision,
                    link.variant_id.as_str(),
                    format!("{}.{capture}", link.step_id),
                );
                outputs.push((key, format!("{position}.{capture}")));
            }
            actions.push(action);
        }
        if let Some(gap) = control_gaps(actions.iter().map(|action| &action.step), "").first() {
            bail!("{}: {}", gap.path, gap.message);
        }
        Ok(actions)
    }
}

// Keep prior outputs individually addressable when the same step runs twice.
type Output<'a> = ((&'a str, u32, &'a str, String), String);

impl ProcedureStep {
    fn action(
        &self,
        case: &Case,
        outputs: &[Output<'_>],
        prior: Option<&BTreeMap<String, String>>,
    ) -> Result<ProcedureAction> {
        let row = case.resolve(&self.variant_id)?;
        let index = row
            .steps
            .iter()
            .position(|step| step.id == self.step_id)
            .with_context(|| format!("missing source step '{}'", self.step_id))?;
        let mut step = row.steps[index].clone();
        ensure!(
            !step.action.trim().is_empty(),
            "source step needs an action"
        );
        let mut bindings = prior.cloned().unwrap_or_default();
        for (name, output) in &self.bindings {
            id(name)?;
            ensure!(
                step.inputs.contains(name),
                "step does not use input '{name}'"
            );
            ensure!(
                outputs.iter().any(|(_, saved)| saved == output),
                "no live earlier capture '{output}' for input '{name}'"
            );
            bindings.insert(name.clone(), output.clone());
        }
        let mut inputs = row.variant.inputs;
        for (name, output) in &bindings {
            inputs.insert(name.clone(), json!({"$output":output}));
        }

        for (check, source) in step.checks.iter_mut().zip(&case.steps[index].checks) {
            let expected = source
                .expected
                .as_ref()
                .or_else(|| row.variant.expected.get(&check.id));
            let Some(value) = expected else { continue };
            match reference(value)? {
                Some(("$input", key)) => check.expected = Some(inputs[key].clone()),
                Some(("$output", key)) => {
                    let source = (
                        case.id.as_str(),
                        case.revision,
                        self.variant_id.as_str(),
                        key.to_owned(),
                    );
                    let (_, output) = outputs
                        .iter()
                        .rfind(|(key, _)| key == &source)
                        .with_context(|| {
                            format!("check '{}' needs earlier output '{key}'", check.id)
                        })?;
                    check.expected = Some(json!({"$output":output}));
                }
                _ => {}
            }
        }
        let unresolved = row
            .unresolved
            .into_iter()
            .filter(|id| step.checks.iter().any(|check| check.id == *id))
            .collect();
        Ok(ProcedureAction {
            source: self.clone(),
            step,
            inputs,
            bindings,
            unresolved,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn case() -> Case {
        Case::parse(include_str!("rename.json")).unwrap()
    }

    pub(crate) fn procedure() -> Procedure {
        serde_json::from_value(json!({
            "schema_version":1, "revision":1, "id":"rename-and-read", "title":"Rename and read",
            "setup":"Create a shared record.", "cleanup":"Delete the shared record.",
            "interface":"API", "outcome":"Fresh read shows new name.",
            "steps":[
                {"case_id":"rename","revision":3,"variant_id":"editor","step_id":"target","before":"ready","after":"found"},
                {"case_id":"rename","revision":3,"variant_id":"editor","step_id":"request","before":"found","after":"saved"},
                {"case_id":"rename","revision":3,"variant_id":"editor","step_id":"reload","before":"saved","after":"read"}
            ]
        })).unwrap()
    }

    #[test]
    fn suites_share_but_never_duplicate_a_case() {
        let mut suite: Suite = serde_json::from_value(json!({
            "schema_version":1,"id":"roles","revision":1,"title":"Access",
            "purpose":"Change permissions","boundary":"API","setup":"Accounts","case_ids":["rename"]
        }))
        .unwrap();
        suite.validate_cases(&[case()]).unwrap();
        assert!(suite.validate_cases(&[]).is_err());
        assert!(suite.validate_cases(&[case(), case()]).is_err());
        suite.case_ids.push("rename".into());
        assert!(suite.validate().is_err());
    }

    #[test]
    fn journeys_only_include_selected_checks_and_rebind_prior_observations() {
        let actions = procedure().resolve(&[case()]).unwrap();
        assert_eq!(actions.len(), 3);
        assert_eq!(
            actions[2].step.checks[0].expected,
            Some(json!({"$output":"1.key"}))
        );
        assert_eq!(actions[2].step.checks[1].expected, Some(json!("Final")));
        assert!(!actions.iter().any(|a| a.step.cleanup));
        assert_eq!(actions[2].source.variant_id, "editor");
    }

    #[test]
    fn cross_case_input_bindings_change_dependent_expectations_together() {
        let mut plan = procedure();
        let mut other = case();
        other.id = "lookup".into();
        other.steps[1].checks[0].expected = Some(json!({"$input":"name"}));
        for variant in &mut other.variants {
            variant.expected.remove("status");
        }
        plan.steps[1].case_id = "lookup".into();
        plan.steps[1].bindings.insert("name".into(), "1.key".into());
        let actions = plan.resolve(&[case(), other]).unwrap();
        assert_eq!(actions[1].inputs["name"], json!({"$output":"1.key"}));
        assert_eq!(
            actions[1].step.checks[0].expected,
            Some(actions[1].inputs["name"].clone())
        );
    }

    #[test]
    fn journey_must_include_the_resume_after_a_selected_pause() {
        let mut case = case();
        case.steps[0].actor = "Owner".into();
        case.steps[0].control = "pause".into();
        case.steps[2].control = "resume".into();
        let mut plan = procedure();
        plan.validate(std::slice::from_ref(&case)).unwrap();
        plan.steps.pop();
        assert!(plan.validate(&[case]).is_err());
    }

    #[test]
    fn repeated_steps_keep_each_capture_addressable() {
        let mut plan = procedure();
        let mut repeat = plan.steps[0].clone();
        repeat.before = repeat.after.clone();
        plan.steps.insert(1, repeat);
        plan.steps[2].bindings.insert("name".into(), "1.key".into());
        let actions = plan.resolve(&[case()]).unwrap();
        assert_eq!(actions[2].inputs["name"], json!({"$output":"1.key"}));
        assert_eq!(actions[3].bindings["name"], "1.key");
        assert_eq!(
            actions[3].step.checks[0].expected,
            Some(json!({"$output":"2.key"}))
        );
        assert_eq!(
            actions[3].step.checks[1].expected,
            Some(json!({"$output":"1.key"}))
        );
    }

    #[test]
    fn reject_stale_missing_future_or_released_outputs_and_discontinuous_state() {
        let mut plan = procedure();
        plan.steps[1].revision = 4;
        assert!(plan.validate(&[case()]).is_err());
        let mut plan = procedure();
        plan.steps[1].before = "lost".into();
        assert!(plan.validate(&[case()]).is_err());
        let mut plan = procedure();
        plan.steps[1].bindings.insert("name".into(), "2.key".into());
        assert!(plan.validate(&[case()]).is_err());
        let mut plan = procedure();
        plan.steps[1].step_id = "remove".into();
        assert!(plan.validate(&[case()]).is_err());
        let mut plan = procedure();
        plan.steps.remove(0);
        assert!(plan.validate(&[case()]).is_err());
        let mut plan = procedure();
        plan.cleanup.clear();
        assert!(plan.validate(&[case()]).is_err());
    }
}
