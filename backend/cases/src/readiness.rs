use std::collections::BTreeSet;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AUTOMATED_COMPARISONS, Case, Check, MANUAL_COMPARISONS, Step};

/// Which handoff to validate. A successful check never grants user acceptance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Draft,
    Implement,
    Accept,
}

/// A blocking issue prevents saving. Other issues keep the design in draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub path: String,
    pub message: String,
    pub blocking: bool,
}

impl Diagnostic {
    fn gap(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            blocking: false,
        }
    }
}

/// Cutting steps from a valid case can also cut the matching resume.
pub(crate) fn control_gaps<'a>(
    steps: impl IntoIterator<Item = &'a Step>,
    default_actor: &'a str,
) -> Vec<Diagnostic> {
    let mut gaps = vec![];
    let mut paused = BTreeSet::new();
    for step in steps {
        let actor = if step.actor.trim().is_empty() {
            default_actor
        } else {
            &step.actor
        };
        let message = match step.control.as_str() {
            "pause" if !paused.insert(actor) => format!("'{actor}' is already paused."),
            "resume" if !paused.remove(actor) => format!("'{actor}' has no matching pause."),
            _ => continue,
        };
        gaps.push(Diagnostic::gap(
            format!("steps[{}].control", step.id),
            message,
        ));
    }
    for actor in paused {
        gaps.push(Diagnostic::gap(
            "steps",
            format!("Resume '{actor}' after the pause."),
        ));
    }
    gaps
}

impl Check {
    /// Drafts can retain a proposed comparison until the designer chooses a supported ID.
    pub fn supported_comparison(&self) -> bool {
        AUTOMATED_COMPARISONS.contains(&self.comparison.as_str())
            || MANUAL_COMPARISONS.contains(&self.comparison.as_str())
    }

    pub(crate) fn missing_fields(&self, manual: bool) -> Vec<&'static str> {
        let mut fields = vec![];
        for (field, value) in [("observed", &self.observed), ("evidence", &self.evidence)] {
            if value.trim().is_empty() {
                fields.push(field);
            }
        }
        if !self.supported_comparison() {
            fields.push("comparison");
        }
        if self.tolerance.is_some() && !matches!(self.comparison.as_str(), "eq" | "ne") {
            fields.push("tolerance");
        }
        let needs_owner = manual
            || !self.manual_by.is_empty()
            || MANUAL_COMPARISONS.contains(&self.comparison.as_str());
        if needs_owner && self.manual_by.trim().is_empty() {
            fields.push("manual_by");
        }
        fields
    }
}

impl Case {
    /// Only a native test can supply a captured value for a later comparison.
    pub(crate) fn manual_only(&self) -> bool {
        self.implementation == "manual" || self.checks().all(|c| !c.manual_by.is_empty())
    }

    /// Return precise gaps for a reviewer, including the variant and check ID
    /// for each missing required expectation.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        match self.validate_draft() {
            Ok(()) => self.gaps(Mode::Accept),
            Err(error) => vec![Diagnostic {
                path: "$".to_owned(),
                message: format!("{error:#}"),
                blocking: true,
            }],
        }
    }

    /// Drafts need valid IDs and references. Writers may start with complete,
    /// independent checks. Approval requires every required check in every row.
    pub fn validate(&self, mode: Mode) -> Result<()> {
        self.validate_draft()?;
        if mode != Mode::Draft
            && let Some(issue) = self.gaps(mode).first()
        {
            bail!("{}: {}", issue.path, issue.message);
        }
        Ok(())
    }

    /// A generated trial count describes the run. It cannot also prove the rule.
    pub fn generation_expectation(&self) -> Value {
        json!({
            "generator": self.parameters.get("generator"),
            "actual": self.parameters.get("trials"),
            "replay": self.parameters.get("replay"),
        })
    }

    /// The order of two ordinary results alone cannot establish a controlled pause.
    pub fn has_schedule_signals(&self) -> bool {
        self.steps.iter().any(|s| s.control == "pause")
            && control_gaps(&self.steps, &self.actor).is_empty()
            && self
                .steps
                .iter()
                .filter(|s| !s.control.is_empty())
                .all(|s| {
                    !s.cleanup
                        && s.checks
                            .iter()
                            .any(|c| c.required && c.manual_by.is_empty())
                })
    }

    fn validate_method(&self) -> Result<()> {
        let parameters = serde_json::to_value(&self.parameters)?;
        airstrike_methods::validate(&self.method, &self.implementation, &parameters)?;
        if self.method == "schedule" {
            ensure!(
                self.has_schedule_signals(),
                "Set control to pause and resume on steps for the same actor. Require a native signal check at each step."
            );
        }
        if self.method == "property" {
            let expected = self.generation_expectation();
            for row in self.resolve_all()? {
                let mut native = row
                    .steps
                    .iter()
                    .filter(|s| !s.cleanup)
                    .flat_map(|s| &s.checks)
                    .filter(|c| c.required && c.manual_by.is_empty() && c.expected.is_some());
                ensure!(
                    native
                        .clone()
                        .any(|c| c.comparison == "eq" && c.expected.as_ref() == Some(&expected)),
                    "Add a required native generation check with expected {expected}."
                );
                ensure!(
                    native.any(|c| c.expected.as_ref() != Some(&expected)
                        && (self.failure_check.is_empty() || c.id == self.failure_check)),
                    "Add a separate required native invariant check. Use its ID for failure_check."
                );
            }
        }
        if matches!(self.method.as_str(), "decision_table" | "pairwise") {
            let mut variants = serde_json::to_value(&self.variants)?;
            if self.method == "decision_table" {
                // A shared expectation can still vary by row through an input reference.
                for (index, row) in self.resolve_all()?.iter().enumerate() {
                    for check in row.steps.iter().flat_map(|s| &s.checks) {
                        if let Some(expected) = &check.expected {
                            variants[index]["expected"][&check.id] = expected.clone();
                        }
                    }
                }
            }
            airstrike_methods::validate_variants(&self.method, &parameters, &variants)?;
        }
        Ok(())
    }

    fn gaps(&self, mode: Mode) -> Vec<Diagnostic> {
        let mut gaps = vec![];
        for (field, text) in [
            ("actor", &self.actor),
            ("operation", &self.operation),
            ("boundary", &self.boundary),
            ("setup", &self.setup),
            ("cleanup", &self.cleanup),
            ("method", &self.method),
            ("implementation", &self.implementation),
        ] {
            if text.trim().is_empty() {
                gaps.push(Diagnostic::gap(field, "Provide a value."));
            }
        }
        if mode == Mode::Accept {
            for (field, text) in [
                ("guarantee", &self.guarantee),
                ("basis", &self.basis),
                ("risk", &self.risk),
            ] {
                if text.trim().is_empty() {
                    gaps.push(Diagnostic::gap(field, "Provide a value."));
                }
            }
            if self.obligation_ids.is_empty() {
                gaps.push(Diagnostic::gap(
                    "obligation_ids",
                    "Link a scope obligation.",
                ));
            }
            if !self.open_questions.is_empty() {
                gaps.push(Diagnostic::gap(
                    "open_questions",
                    "Resolve the open questions.",
                ));
            }
            if !self.failure_check.is_empty()
                && !self
                    .steps
                    .iter()
                    .filter(|step| !step.cleanup)
                    .flat_map(|step| &step.checks)
                    .any(|check| check.required && check.id == self.failure_check)
            {
                gaps.push(Diagnostic::gap(
                    "failure_check",
                    "Name the required behavior check that exposes the failure.",
                ));
            }
        }
        if !self.method.is_empty()
            && !self.implementation.is_empty()
            && let Err(error) = self.validate_method()
        {
            gaps.push(Diagnostic::gap("parameters", format!("{error:#}")));
        }
        if self.variants.is_empty() {
            gaps.push(Diagnostic::gap("variants", "Add at least one variant."));
        }
        self.step_gaps(mode, &mut gaps);
        gaps
    }

    fn step_gaps(&self, mode: Mode, gaps: &mut Vec<Diagnostic>) {
        gaps.extend(control_gaps(&self.steps, &self.actor));
        let manual_only = self.manual_only();
        let mut behavior = false;
        let mut ready = false;
        for step in &self.steps {
            let path = format!("steps[{}]", step.id);
            if step.action.trim().is_empty() {
                gaps.push(Diagnostic::gap(
                    format!("{path}.action"),
                    "Specify the action.",
                ));
            }
            for check in &step.checks {
                let missing = check.missing_fields(self.implementation == "manual");
                if mode == Mode::Accept {
                    for field in &missing {
                        let reason = match *field {
                            "comparison" => "Choose a supported comparison.",
                            "tolerance" => "Only eq and ne use a tolerance.",
                            "manual_by" => "Assign a person to judge this observation.",
                            _ => "Provide a value.",
                        };
                        gaps.push(Diagnostic::gap(
                            format!("{path}.checks[{}].{field}", check.id),
                            reason,
                        ));
                    }
                }
                behavior |= check.required && !step.cleanup;
                for variant in &self.variants {
                    let expected = check
                        .expected
                        .as_ref()
                        .or_else(|| variant.expected.get(&check.id));
                    if manual_only && expected.is_some_and(|v| v.get("$output").is_some()) {
                        gaps.push(Diagnostic::gap(
                            format!("variants[{}].expected[{}]", variant.id, check.id),
                            "A manual test cannot record $output. Use a literal, $input or judgment with a written comparison rule.",
                        ));
                    } else if expected.is_some() {
                        ready |= !step.cleanup && missing.is_empty();
                    } else if check.required && mode == Mode::Accept {
                        gaps.push(Diagnostic::gap(
                            format!("variants[{}].expected[{}]", variant.id, check.id),
                            format!(
                                "Step '{}' needs an expectation for check '{}'.",
                                step.id, check.id
                            ),
                        ));
                    }
                }
            }
        }
        if mode == Mode::Accept && !behavior {
            gaps.push(Diagnostic::gap(
                "steps",
                "Add a required behavior check before cleanup.",
            ));
        }
        if mode == Mode::Implement && !ready {
            gaps.push(Diagnostic::gap(
                "steps",
                "No behavior check is ready for implementation.",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Case {
        Case::parse(include_str!("rename.json")).unwrap()
    }

    #[test]
    fn a_schedule_needs_both_observed_control_points() {
        let mut case = example();
        case.method = "schedule".into();
        case.parameters = serde_json::from_value(
            airstrike_methods::method("schedule")
                .unwrap()
                .example
                .clone(),
        )
        .unwrap();
        assert!(case.validate(Mode::Draft).is_ok());
        assert!(case.validate(Mode::Implement).is_err());
        case.steps[0].control = "pause".into();
        case.steps[1].control = "resume".into();
        assert!(case.validate(Mode::Accept).is_err());
        let mut signal = case.steps[1].checks[0].clone();
        signal.id = "paused".into();
        signal.expected = Some(json!(true));
        case.steps[0].checks.push(signal);
        case.validate(Mode::Accept).unwrap();
        case.steps[1].checks[0].manual_by = "Reviewer".into();
        assert!(case.validate(Mode::Accept).is_err());
    }

    #[test]
    fn valid_identity_is_enough_to_start_a_draft() {
        let mut case = Case::parse(r#"{"schema_version":1,"id":"new","revision":1,"title":"Create","suite_id":"documents"}"#).unwrap();
        assert!(case.validate(Mode::Draft).is_ok());
        assert!(case.validate(Mode::Implement).is_err());
        assert!(case.validate(Mode::Accept).is_err());
        assert!(case.diagnostics().iter().all(|issue| !issue.blocking));
        case.schema_version = 2;
        assert!(case.validate(Mode::Draft).is_err());
        assert!(case.diagnostics()[0].blocking);
    }

    #[test]
    fn allow_independent_work_but_trace_missing_check_before_approval() {
        let mut case = example();
        assert!(case.diagnostics().is_empty());
        case.variants[1].expected.remove("saved");
        assert!(case.validate(Mode::Implement).is_ok());
        assert!(case.validate(Mode::Accept).is_err());
        let gaps = case.diagnostics();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].path, "variants[viewer].expected[saved]");
        assert!(!gaps[0].blocking);
        case.variants[1]
            .expected
            .insert("saved".into(), json!(null));
        assert!(case.validate(Mode::Accept).is_ok());
        case.open_questions
            .push("Does null remove the name?".into());
        assert!(case.validate(Mode::Accept).is_err());
    }

    #[test]
    fn cleanup_cannot_stand_in_for_product_behavior() {
        let mut case = example();
        for step in &mut case.steps {
            step.cleanup = true;
        }
        assert!(case.validate(Mode::Implement).is_err());
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[1].cleanup = false;
        case.steps[1].checks[0].required = false;
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[1].checks[0].required = true;
        assert!(case.validate(Mode::Accept).is_err());
        case.failure_check = "status".into();
        assert!(case.validate(Mode::Accept).is_ok());
    }

    #[test]
    fn proposed_comparisons_remain_visible_until_supported_or_assigned() {
        let mut case = example();
        case.steps[2].checks[1].comparison = "looks right".into();
        assert!(case.validate(Mode::Draft).is_ok());
        assert!(case.validate(Mode::Implement).is_ok());
        assert_eq!(case.resolve("viewer").unwrap().unresolved, ["saved"]);
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[2].checks[1].comparison = "judgment".into();
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[2].checks[1].manual_by = "Reviewer".into();
        assert!(case.validate(Mode::Accept).is_ok());
        case.steps[2].checks[1].tolerance = Some(0.1);
        assert!(case.validate(Mode::Accept).is_err());
    }

    #[test]
    fn manual_observations_require_an_owner() {
        let mut case = example();
        case.implementation = "manual".into();
        assert_eq!(case.resolve("viewer").unwrap().unresolved.len(), 4);
        assert!(case.validate(Mode::Implement).is_err());
        assert!(
            case.diagnostics()
                .iter()
                .any(|g| g.path.ends_with("manual_by"))
        );
        for check in case.steps.iter_mut().flat_map(|s| &mut s.checks) {
            check.manual_by = "Test operator".into();
        }
        case.steps[2].checks[0].comparison = "judgment".into();
        case.steps[2].checks[0].expected = Some(json!("Match the ID recorded at setup."));
        assert!(case.validate(Mode::Accept).is_ok());
    }

    #[test]
    fn only_a_native_capture_can_supply_a_manual_expectation() {
        let mut case = example();
        case.steps[2].checks[0].manual_by = "Reviewer".into();
        assert!(case.validate(Mode::Accept).is_ok());
        assert!(case.resolve("viewer").unwrap().unresolved.is_empty());

        for check in case.steps.iter_mut().flat_map(|s| &mut s.checks) {
            check.manual_by = "Reviewer".into();
        }
        assert!(case.validate(Mode::Accept).is_err());
        case.implementation = "manual".into();
        assert!(case.validate(Mode::Draft).is_ok());
        assert_eq!(case.resolve("editor").unwrap().unresolved, ["identity"]);
        let capture = case.steps[2].checks[0].expected.take().unwrap();
        case.variants[0].expected.insert("identity".into(), capture);
        case.variants[1]
            .expected
            .insert("identity".into(), json!("known"));
        let issues = case.diagnostics();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].path, "variants[editor].expected[identity]");
        assert!(issues[0].message.contains("judgment"));
        assert!(case.validate(Mode::Accept).is_err());
        assert!(case.resolve("viewer").unwrap().unresolved.is_empty());
    }

    #[test]
    fn controls_pair_by_actor() {
        let mut case = example();
        case.steps[0].control = "pause".into();
        case.steps[2].control = "resume".into();
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[0].actor = "Owner".into();
        assert!(case.validate(Mode::Accept).is_ok());
    }

    #[test]
    fn check_catalog_versions_parameters_and_resolved_decision_effects() {
        let mut case = example();
        case.method_version = 2;
        assert!(case.validate(Mode::Draft).is_err());
        case.method_version = 1;
        case.method = "boundary".into();
        assert!(case.validate(Mode::Draft).is_ok());
        assert!(case.validate(Mode::Implement).is_err());
        case.method = "decision_table".into();
        case.parameters.insert("conditions".into(), json!(["name"]));
        assert!(case.validate(Mode::Accept).is_err());
        case.parameters.insert("conditions".into(), json!(["role"]));
        assert!(case.validate(Mode::Accept).is_ok());

        case.variants[1] = case.variants[0].clone();
        case.variants[1].id = "second".into();
        case.variants[1]
            .inputs
            .insert("name".into(), json!("Different"));
        assert!(case.validate(Mode::Accept).is_err());
    }

    #[test]
    fn verify_pairwise_claims_against_saved_rows_and_property_replay_parameters() {
        let mut case = example();
        case.method = "pairwise".into();
        case.parameters = serde_json::from_value(json!({
            "factors":{"role":["editor","viewer"], "name":["Final","Other"]},
            "constraints":[], "selection":"pairwise"
        }))
        .unwrap();
        assert!(case.validate(Mode::Draft).is_ok());
        let error = case.validate(Mode::Accept).unwrap_err();
        assert!(error.to_string().contains("incomplete pairwise"));
        case.parameters.insert("selection".into(), json!("sample"));
        assert!(case.validate(Mode::Accept).is_ok());
        case.parameters
            .insert("required".into(), json!([{"role":"viewer","name":"Other"}]));
        assert!(case.validate(Mode::Accept).is_err());

        case.method = "property".into();
        case.parameters = serde_json::from_value(json!({
            "domain":"Valid document names", "generator":"names",
            "rule":"Viewer cannot change a name", "trials":10, "replay":"seed 7"
        }))
        .unwrap();
        assert!(case.validate(Mode::Implement).is_err());
        let mut generated = case.steps[1].checks[0].clone();
        generated.id = "generated".into();
        generated.expected = Some(json!({"generator":"names","actual":10,"replay":"seed 7"}));
        case.steps[1].checks.push(generated);
        assert!(case.validate(Mode::Implement).is_ok());
        case.steps[1].checks[1].manual_by = "Reviewer".into();
        assert!(case.validate(Mode::Accept).is_err());
        case.steps[1].checks[1].manual_by.clear();
        case.parameters.remove("replay");
        assert!(case.validate(Mode::Implement).is_err());
    }
}
