//! Reconcile evidence by native ID, step and check. A native pass alone
//! establishes neither the presence nor the value of a required observation.

use airstrike_cases::Case;
use airstrike_runner::{Attempt, Binding, Outcome::*};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::{AttemptResult, CheckResult, ManualObservation, VariantResult};

fn compare(
    comparison: &str,
    expected: &Value,
    actual: &Value,
    tolerance: Option<f64>,
    judgment: Option<bool>,
) -> Option<bool> {
    // Both JSON integer ranges fit in i128. Converting either operand to f64
    // can hide a one-unit violation above 2^53.
    let integers = || {
        Some((
            actual.as_number()?.as_i128()?,
            expected.as_number()?.as_i128()?,
        ))
    };
    let order = || match integers() {
        Some((a, e)) => Some(a.cmp(&e)),
        None => actual.as_f64()?.partial_cmp(&expected.as_f64()?),
    };
    Some(match comparison {
        "manual" | "judgment" => judgment?,
        "eq" | "ne" => {
            let equal = match tolerance {
                Some(t) => match integers() {
                    // A whole-number difference can use only the whole part
                    // of the validated nonnegative tolerance.
                    Some((a, e)) => a.abs_diff(e) <= t as u128,
                    None => (actual.as_f64()? - expected.as_f64()?).abs() <= t,
                },
                None => actual == expected,
            };
            equal == (comparison == "eq")
        }
        "gt" => order()?.is_gt(),
        "ge" => order()?.is_ge(),
        "lt" => order()?.is_lt(),
        "le" => order()?.is_le(),
        "contains" => match actual {
            Value::String(s) => s.contains(expected.as_str()?),
            Value::Array(items) => items.contains(expected),
            Value::Object(items) => items.contains_key(expected.as_str()?),
            _ => return None,
        },
        "matches" => regex::Regex::new(expected.as_str()?)
            .ok()?
            .is_match(actual.as_str()?),
        _ => return None,
    })
}

impl CheckResult {
    fn evaluate(&mut self, actual: Value, tolerance: Option<f64>, judgment: Option<bool>) {
        self.outcome = Unverified;
        self.reason = "No resolved expectation".into();
        if actual.to_string().contains("[redacted]")
            || self
                .expected
                .as_ref()
                .is_some_and(|v| v.to_string().contains("[redacted]"))
        {
            self.reason = "Value withheld during evidence capture".into();
        } else if let Some(expected) = &self.expected {
            match compare(&self.comparison, expected, &actual, tolerance, judgment) {
                Some(true) => {
                    self.outcome = Passed;
                    self.reason.clear();
                }
                Some(false) => {
                    self.outcome = Failed;
                    self.reason = "Observation violates the expected result".into();
                }
                None => {
                    self.reason = "No judgment or unsupported comparison for these values".into()
                }
            }
        }
        self.actual = Some(actual);
    }
}

fn observations(
    case: &Case,
    variant: &str,
    binding: Option<&Binding>,
    native: Option<&Attempt>,
) -> Result<Vec<CheckResult>> {
    let mut checks = vec![];
    let ordered = matches!(case.method.as_str(), "workflow" | "recovery" | "schedule")
        || case.steps.iter().any(|step| !step.control.is_empty());
    let mut prior_step_end = 0;
    for step in case.resolve(variant)?.steps {
        let mut step_end = prior_step_end;
        for check in step.checks {
            let mut expected = check.expected;
            // Only resolve a reference declared in the design. A literal input
            // can itself be a reference-shaped JSON object.
            let original = case
                .checks()
                .find(|c| c.id == check.id)
                .context("check not in design")?;
            let reference = original.expected.as_ref().or_else(|| {
                case.variants
                    .iter()
                    .find(|v| v.id == variant)?
                    .expected
                    .get(&check.id)
            });
            let capture = reference.and_then(|v| v["$output"].as_str());
            if let Some(name) = capture {
                expected = native.and_then(|n| n.captures.get(name)).cloned();
            }
            let rule = reference.and_then(|v| v["$rule"].as_str());
            if rule.is_some() {
                // A rule ID is not an expected literal. Never load product code.
                expected = None;
            }
            let mut result = CheckResult {
                manual_by: check.manual_by,
                step_id: step.id.clone(),
                check_id: check.id,
                event_lines: Vec::new(),
                required: check.required,
                cleanup: step.cleanup,
                expected,
                comparison: check.comparison,
                actual: None,
                outcome: Unverified,
                reason: "Missing observation at this step".into(),
                manual: None,
            };
            if !result.manual_by.is_empty() {
                result.reason = "Awaiting manual observation".into();
            } else if !binding.is_some_and(|b| b.check_ids.contains(&result.check_id)) {
                result.reason = "Check has no executable binding".into();
            } else if let Some(record) = native {
                let mut seen = false;
                for (offset, event) in record.observations.iter().enumerate() {
                    if event.check_id != result.check_id || event.step_id != result.step_id {
                        continue;
                    }
                    if event.line > 0 {
                        result.event_lines.push(event.line);
                    }
                    // Keep the remaining links without changing the first failure.
                    if result.outcome == Failed {
                        continue;
                    }
                    // A value emitted after the assertion cannot establish an
                    // independent expectation for that earlier checkpoint.
                    if let Some(name) = capture {
                        result.expected = record
                            .capture_offsets
                            .get(name)
                            .filter(|&&prior| prior <= offset)
                            .and_then(|_| record.captures.get(name))
                            .cloned();
                    }
                    if event.outcome == Passed {
                        result.evaluate(event.actual.clone(), check.tolerance, None);
                    } else {
                        // The prerequisite event uses null as a placeholder.
                        // A comparison against a real JSON null is different.
                        result.actual = (event.outcome != Blocked || !event.actual.is_null())
                            .then(|| event.actual.clone());
                        result.outcome = event.outcome;
                        result.reason.clone_from(&event.reason);
                    }
                    // No later event may erase a witnessed violation. Repeated
                    // non-failures do not prove which observation was intended.
                    if result.outcome == Failed {
                        continue;
                    }
                    // Checkpoints in a sequence have a defined order. Checks
                    // at the same step may interleave.
                    if ordered && check.required {
                        if offset < prior_step_end && result.outcome == Passed {
                            result.outcome = Unverified;
                            result.reason = "Evidence precedes an earlier required step".into();
                        }
                        step_end = step_end.max(offset + 1);
                    }
                    if seen {
                        result.actual = None;
                        result.outcome = Unverified;
                        result.reason = "Ambiguous repeated observation".into();
                    }
                    seen = true;
                }
            }
            if let Some(id) = rule
                && result.outcome == Unverified
            {
                result.reason = format!("No frozen value for reference rule {id}");
            }
            checks.push(result);
        }
        prior_step_end = step_end;
    }
    Ok(checks)
}

impl AttemptResult {
    fn record_cleanup(&mut self) {
        let mut checks = self
            .checks
            .iter()
            .filter(|c| c.required && c.cleanup)
            .peekable();
        if !self.started || checks.peek().is_none() {
            return;
        }
        if checks.clone().any(|c| c.outcome == Failed) {
            self.cleanup = Some(Failed);
            self.pending_cleanup_checks = false;
        } else if self.pending_cleanup_checks || self.cleanup.is_none_or(|o| o == Passed) {
            self.pending_cleanup_checks = checks.any(|c| c.outcome != Passed);
            self.cleanup = Some(if self.pending_cleanup_checks {
                Unverified
            } else {
                Passed
            });
        }
    }

    /// Count native generator evidence only. A missing count is not a measured zero.
    pub fn observed_trials(&self, case: &Case) -> Option<(u64, bool)> {
        if case.method != "property" || !self.started || self.native_outcome.is_none() {
            return None;
        }
        let expected = case.generation_expectation();
        let parameters = json!(case.parameters);
        let mut counts = self
            .checks
            .iter()
            .filter(|c| {
                c.required
                    && !c.cleanup
                    && c.manual_by.is_empty()
                    && c.manual.is_none()
                    && c.comparison == "eq"
                    && c.expected.as_ref() == Some(&expected)
            })
            .filter_map(|c| {
                let result =
                    airstrike_methods::property_coverage(&parameters, c.actual.as_ref()?).ok()?;
                Some((result["actual"].as_u64()?, result["complete"].as_bool()?))
            });
        let first = counts.next()?;
        counts.all(|other| other == first).then_some(first)
    }

    fn settle(&mut self, case: &Case) {
        let mut generated = true;
        if case.method == "property" {
            (self.trials, generated) = self.observed_trials(case).unwrap_or((0, false));
            let expected = case.generation_expectation();
            generated &= self.checks.iter().any(|c| {
                c.required
                    && !c.cleanup
                    && c.manual_by.is_empty()
                    && c.manual.is_none()
                    && c.expected.is_some()
                    && c.expected.as_ref() != Some(&expected)
                    && (case.failure_check.is_empty() || c.check_id == case.failure_check)
            });
        }
        // Keep a failed behavior or native assertion as the primary reason
        // even when a required cleanup observation also failed.
        if let Some(check) = self
            .checks
            .iter()
            .filter(|c| c.outcome == Failed)
            .min_by_key(|c| c.cleanup)
            && (!check.cleanup || self.native_outcome != Some(Failed))
        {
            self.outcome = Failed;
            self.reason = format!(
                "{} at {} failed. {}",
                check.check_id, check.step_id, check.reason
            );
        } else if let Some(check) = self
            .checks
            .iter()
            .find(|c| c.required && c.outcome == Blocked)
            && matches!(self.native_outcome, None | Some(Skipped | Blocked | Passed))
        {
            self.outcome = Blocked;
            self.reason.clone_from(&check.reason);
        } else if let Some(native) = self.native_outcome.filter(|x| *x != Passed) {
            self.outcome = native;
        } else if !self.pending_cleanup_checks && self.cleanup.is_some_and(|o| o != Passed) {
            self.outcome = Incomplete;
            self.reason = "Required cleanup is unconfirmed".into();
        } else if !self.checks.iter().any(|c| c.required && !c.cleanup) {
            self.outcome = Unverified;
            self.reason = "No required behavior check".into();
        } else if let Some(check) = self
            .checks
            .iter()
            .find(|c| c.required && c.outcome != Passed)
        {
            self.outcome = Unverified;
            self.reason = format!("{} at {}. {}", check.check_id, check.step_id, check.reason);
        } else if case.method == "schedule" && !case.has_schedule_signals() {
            self.outcome = Unverified;
            self.reason = "Missing required pause or resume signal check".into();
        } else if !generated {
            self.outcome = Unverified;
            self.reason =
                "Missing or inconsistent native invariant, trial count, generator or replay data"
                    .into();
        } else {
            self.outcome = Passed;
            self.reason.clear();
        }
    }
}

impl VariantResult {
    /// Preserve the first failure. A successful retry is visible beside it.
    pub(crate) fn refresh(&mut self) {
        if let Some(attempt) = self
            .attempts
            .iter()
            .find(|a| a.outcome == Failed)
            .or(self.attempts.last())
        {
            self.outcome = attempt.outcome;
            self.reason.clone_from(&attempt.reason);
            // The last attempt can complete before the operator confirms
            // cleanup of an earlier attempt. Use the same hold as the batch.
            if self.outcome == Passed
                && let Some(pending) = self
                    .attempts
                    .iter()
                    .find(|a| a.cleanup.is_some_and(|state| state != Passed))
            {
                self.outcome = Incomplete;
                self.reason = format!("Cleanup is unconfirmed for attempt {}.", pending.attempt);
            }
        }
    }

    pub(crate) fn record(
        &mut self,
        case: &Case,
        binding: Option<&Binding>,
        native: Option<&Attempt>,
        evidence: &[String],
    ) -> Result<()> {
        ensure!(
            self.case_id == case.id && self.revision == case.revision,
            "case revision mismatch"
        );
        if let Some(native) = native {
            ensure!(
                native.native_id == self.native_id && !self.native_id.is_empty(),
                "native ID mismatch"
            );
            ensure!(
                binding.is_some_and(|b| b.native_id == native.native_id
                    && b.case_id == case.id
                    && b.variant_id == self.variant_id
                    && b.revision == case.revision
                    && b.profile_id == self.profile_id),
                "binding mismatch"
            );
        }
        let mut attempt = AttemptResult {
            attempt: u32::try_from(self.attempts.len() + 1)?,
            native_attempt: native.map_or(0, |n| n.attempt),
            started: native.is_some_and(|n| n.started),
            native_outcome: native.map(|n| n.outcome),
            outcome: Unverified,
            reason: native.map_or_else(String::new, |n| n.reason.clone()),
            cleanup: native.and_then(|n| n.cleanup),
            pending_cleanup_checks: false,
            checks: observations(case, &self.variant_id, binding, native)?,
            evidence: evidence.to_owned(),
            trials: native.map_or(0, |n| n.trials),
            duration_ms: native.and_then(|n| n.duration_ms),
        };
        attempt.settle(case);
        // Native wrappers start before they can check their prerequisites.
        // Retain the invocation and its verdict, but do not count an action
        // when the only evidence is a missing prerequisite.
        if attempt.outcome == Blocked
            && native.is_some_and(|n| {
                n.trials == 0
                    && n.captures.is_empty()
                    && n.observations
                        .iter()
                        .all(|o| o.outcome == Blocked && o.actual.is_null())
            })
        {
            attempt.started = false;
        }
        attempt.record_cleanup();
        self.attempts.push(attempt);
        self.refresh();
        Ok(())
    }

    pub(crate) fn observe(&mut self, case: &Case, observation: ManualObservation) -> Result<()> {
        ensure!(
            self.case_id == observation.case_id
                && self.revision == observation.revision
                && self.target == observation.target
                && self.variant_id == observation.variant_id
                && self.case_id == case.id
                && self.revision == case.revision,
            "wrong manual observation identity"
        );
        ensure!(
            [
                &observation.observer,
                &observation.action,
                &observation.evidence
            ]
            .iter()
            .all(|s| !s.trim().is_empty()),
            "observer, action and evidence required"
        );
        let attempt = self
            .attempts
            .iter_mut()
            .find(|a| a.attempt == observation.attempt)
            .context("unknown attempt")?;
        let check = attempt
            .checks
            .iter_mut()
            .find(|c| c.check_id == observation.check_id)
            .context("unknown manual check")?;
        ensure!(
            !check.manual_by.is_empty(),
            "automated check cannot take a manual result"
        );
        ensure!(
            check.manual.is_none(),
            "manual observation already recorded"
        );
        let spec = case
            .checks()
            .find(|c| c.id == check.check_id)
            .context("check not in design")?;
        check.evaluate(
            observation.actual.clone(),
            spec.tolerance,
            observation.judgment,
        );
        check.manual = Some(observation);
        // A human starts a manual-only attempt. On a mixed attempt, preserve
        // any missing native start and its reason unless a check failed.
        attempt.started |= self.native_id.is_empty();
        if attempt.started || check.outcome == Failed {
            attempt.settle(case);
            attempt.record_cleanup();
        }
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{campaign, observation};
    use airstrike_runner::Observation;

    fn sample() -> (Case, Binding, VariantResult, Attempt) {
        let mut campaign = campaign();
        let binding = campaign.bindings.pop().unwrap();
        let row = VariantResult {
            build: "app-2".into(),
            case_id: "rename".into(),
            revision: 3,
            variant_id: "viewer".into(),
            target: "local".into(),
            profile_id: "api".into(),
            native_id: binding.native_id.clone(),
            outcome: Unverified,
            reason: String::new(),
            attempts: vec![],
        };
        let native = Attempt {
            native_id: row.native_id.clone(),
            attempt: 1,
            outcome: Passed,
            reason: String::new(),
            observations: vec![Observation {
                line: 1,
                step_id: "request".into(),
                check_id: "status".into(),
                actual: json!(403),
                outcome: Passed,
                reason: String::new(),
            }],
            attachments: vec![],
            duration_ms: Some(5),
            cleanup: None,
            started: true,
            trials: 0,
            captures: Default::default(),
            capture_offsets: Default::default(),
        };
        (campaign.cases.pop().unwrap(), binding, row, native)
    }

    #[test]
    fn repeated_observations_cannot_hide_a_violation_or_supply_a_pass() {
        let (case, binding, mut row, mut native) = sample();
        native.observations.push(native.observations[0].clone());
        native.observations[1].line = 7;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert_eq!(row.attempts[0].checks[0].event_lines, [1, 7]);
        native.outcome = Incomplete;
        native.observations[0].outcome = Failed;
        native.observations[0].actual = json!(200);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[1].outcome, Failed);
        assert_eq!(row.attempts[1].checks[0].actual, Some(json!(200)));
        assert_eq!(row.attempts[1].checks[0].event_lines, [1, 7]);
        native.observations.reverse();
        native.observations[1].outcome = Passed;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[2].outcome, Failed);
        native.observations.clear();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert!(row.attempts[3].checks[0].event_lines.is_empty());
    }

    #[test]
    fn a_pinned_rule_is_not_a_literal_expected_value() {
        let (mut case, binding, mut row, mut native) = sample();
        case.rules.insert("policy".into(), "1".into());
        case.steps[1].checks[0].expected = Some(json!({"$rule":"policy"}));
        native.observations[0].actual = json!({"$rule":"policy"});
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert!(row.reason.contains("reference rule policy"));
        assert!(row.attempts[0].checks[0].expected.is_none());
    }

    #[test]
    fn resolved_rule_literals_drive_the_observation_comparison() {
        let (mut case, binding, mut row, mut native) = sample();
        case.rules.insert("policy".into(), "1".into());
        case.steps[1].checks[0].expected = Some(json!({"$rule":"policy"}));
        let frozen = case
            .with_rule_values(|path| {
                assert_eq!(path, "fixtures/rules/policy.json");
                Ok(json!({"id":"policy", "version":"1", "expected":403}))
            })
            .unwrap();
        row.record(&frozen, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Passed);
        assert_eq!(row.attempts[0].checks[0].expected, Some(json!(403)));
        native.observations[0].actual = json!(200);
        row.record(&frozen, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Failed);
    }

    #[test]
    fn a_redaction_never_satisfies_an_inequality() {
        let (mut case, binding, mut row, mut native) = sample();
        case.steps[1].checks[0].comparison = "ne".into();
        native.observations[0].actual = json!({"value":"[redacted]"});
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert!(row.reason.contains("withheld"));
    }

    #[test]
    fn unavailable_runtime_capability_is_a_block_even_when_the_framework_skips() {
        let (case, binding, mut row, mut native) = sample();
        native.outcome = Skipped;
        let event = &mut native.observations[0];
        event.actual = Value::Null;
        event.outcome = Blocked;
        event.reason = "No display".into();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Blocked);
        assert_eq!(row.reason, "No display");
        let first = &row.attempts[0];
        assert!(!first.started);
        assert_eq!(first.native_outcome, Some(Skipped));
        assert_eq!(first.checks[0].actual, None);
        native.outcome = Passed;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[1].outcome, Blocked);
        assert!(!row.attempts[1].started);
        native.captures.insert("request.id".into(), json!("saved"));
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert!(row.attempts[2].started);
    }

    #[test]
    fn null_can_still_be_the_observed_product_value() {
        let (case, binding, mut row, mut native) = sample();
        native.observations[0].actual = Value::Null;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Failed);
        assert!(row.attempts[0].started);
        assert_eq!(row.attempts[0].checks[0].actual, Some(Value::Null));
    }

    #[test]
    fn native_success_needs_bound_evidence_at_the_right_step() {
        let (case, binding, mut row, mut native) = sample();
        native.observations[0].step_id = "read".into();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        native.observations.clear();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        native.native_id = "other".into();
        assert!(
            row.record(&case, Some(&binding), Some(&native), &[])
                .is_err()
        );
    }

    #[test]
    fn failed_check_survives_interruption_bad_cleanup_and_retry() {
        let (case, binding, mut row, mut native) = sample();
        native.observations[0].actual = json!(200);
        native.outcome = Incomplete;
        native.cleanup = Some(Failed);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        native.observations[0].actual = json!(403);
        native.outcome = Passed;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        native.cleanup = Some(Passed);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Failed);
        assert_eq!(row.attempts[0].cleanup, Some(Failed));
        assert_eq!(row.attempts[1].outcome, Incomplete);
        assert_eq!(row.attempts[2].attempt, 3);
        assert_eq!(row.attempts[2].outcome, Passed);
    }

    #[test]
    fn required_cleanup_is_recorded_only_after_an_action_starts() {
        let (mut case, mut binding, mut row, mut native) = sample();
        let mut cleanup = case.steps[1].clone();
        cleanup.id = "restore".into();
        cleanup.cleanup = true;
        cleanup.checks[0].id = "removed".into();
        case.steps.push(cleanup);
        binding.check_ids.push("removed".into());
        native.observations[0].actual = Value::Null;
        native.observations[0].outcome = Blocked;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert!(!row.attempts[0].started);
        assert_eq!(row.attempts[0].cleanup, None);

        native.observations[0].outcome = Passed;
        native.observations[0].actual = json!(200);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[1].cleanup, Some(Unverified));
        let mut event = native.observations[0].clone();
        event.step_id = "restore".into();
        event.check_id = "removed".into();
        native.observations.push(event);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[2].cleanup, Some(Failed));
        native.observations[1].actual = json!(403);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[3].cleanup, Some(Passed));
        for attempt in &row.attempts[1..] {
            assert_eq!(attempt.outcome, Failed);
            assert!(attempt.reason.starts_with("status at request failed"));
        }
        native.outcome = Failed;
        native.reason = "Native assertion failed".into();
        native.observations[0].actual = json!(403);
        native.observations[1].actual = json!(200);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[4].reason, native.reason);
        assert_eq!(row.attempts[4].cleanup, Some(Failed));
    }

    #[test]
    fn a_passing_retry_waits_for_cleanup_of_every_attempt() {
        let (mut case, binding, mut row, mut native) = sample();
        let mut cleanup = case.steps[1].clone();
        cleanup.id = "restore".into();
        cleanup.cleanup = true;
        cleanup.checks[0].id = "released".into();
        cleanup.checks[0].manual_by = "operator".into();
        case.steps.push(cleanup);
        native.outcome = Incomplete;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        native.attempt = 2;
        native.outcome = Passed;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();

        let mut review = observation();
        review.check_id = "released".into();
        review.attempt = 2;
        row.observe(&case, review.clone()).unwrap();
        assert_eq!(row.attempts[1].outcome, Passed);
        assert_eq!(row.attempts[0].cleanup, Some(Unverified));
        assert_eq!(row.outcome, Incomplete);
        assert!(row.reason.contains("attempt 1"));

        review.attempt = 1;
        row.observe(&case, review).unwrap();
        assert_eq!(row.attempts[0].cleanup, Some(Passed));
        assert_eq!(row.outcome, Passed);
    }

    #[test]
    fn manual_cleanup_can_resolve_only_the_missing_case_observation() {
        let (mut case, binding, row, mut native) = sample();
        let mut cleanup = case.steps[1].clone();
        cleanup.id = "restore".into();
        cleanup.cleanup = true;
        cleanup.checks[0].id = "review".into();
        cleanup.checks[0].manual_by = "operator".into();
        case.steps.push(cleanup);
        let mut review = observation();
        review.check_id = "review".into();
        for lost in [None, Some(Unverified), Some(Incomplete), Some(Failed)] {
            let mut trial = row.clone();
            native.cleanup = lost;
            trial
                .record(&case, Some(&binding), Some(&native), &[])
                .unwrap();
            assert_eq!(trial.attempts[0].cleanup, lost.or(Some(Unverified)));
            trial.observe(&case, review.clone()).unwrap();
            assert_eq!(trial.attempts[0].cleanup, lost.or(Some(Passed)));
            assert_eq!(
                trial.outcome,
                if lost.is_some() { Incomplete } else { Passed }
            );
        }
        let mut manual = row;
        manual.native_id.clear();
        case.steps[1].checks[0].manual_by = "operator".into();
        manual.record(&case, None, None, &[]).unwrap();
        assert_eq!(manual.attempts[0].cleanup, None);
        manual.observe(&case, observation()).unwrap();
        assert_eq!(manual.outcome, Unverified);
        assert_eq!(manual.attempts[0].cleanup, Some(Unverified));
        review.actual = json!(200);
        manual.observe(&case, review).unwrap();
        assert_eq!(manual.attempts[0].cleanup, Some(Failed));
        assert!(!manual.retry_candidate());
    }

    fn reversed_steps() -> (Case, Binding, VariantResult, Attempt) {
        let (mut case, mut binding, row, mut native) = sample();
        let mut first = case.steps[1].checks[0].clone();
        first.id = "initial".into();
        case.steps[0].checks.push(first);
        binding.check_ids.push("initial".into());
        let mut initial = native.observations[0].clone();
        initial.step_id = "read".into();
        initial.check_id = "initial".into();
        native.observations.push(initial);
        (case, binding, row, native)
    }

    #[test]
    fn a_retry_observation_cannot_stand_in_for_state_before_recovery() {
        for method in ["workflow", "recovery"] {
            let (mut case, binding, mut row, mut native) = reversed_steps();
            case.method = method.into();
            row.record(&case, Some(&binding), Some(&native), &[])
                .unwrap();
            assert_eq!(row.outcome, Unverified, "{method}");
            assert!(row.reason.contains("precedes"));
            native.observations.reverse();
            row.record(&case, Some(&binding), Some(&native), &[])
                .unwrap();
            assert_eq!(row.outcome, Passed, "{method}");
        }
    }

    #[test]
    fn required_evidence_must_follow_declared_pause_and_resume_order() {
        let (mut case, binding, mut row, mut native) = reversed_steps();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Passed);
        case.method = "schedule".into();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert!(row.reason.contains("precedes"));
        native.observations.reverse();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert!(row.reason.contains("pause"));
        native.observations.reverse();
        case.steps[0].control = "pause".into();
        case.steps[1].control = "resume".into();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert!(row.reason.contains("precedes"));
        native.observations.reverse();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Passed);
    }

    #[test]
    fn a_native_pass_cannot_substitute_diagnostics_for_a_captured_object() {
        let (mut case, binding, mut row, mut native) = sample();
        let expected = json!({"name": "A"});
        case.steps[1].checks[0].expected = Some(json!({"$output":"read.key"}));
        native.captures.insert("read.key".into(), expected.clone());
        native.capture_offsets.insert("read.key".into(), 0);
        let bundle = json!({"actual":expected, "matches":true});
        native.observations[0].actual = bundle.clone();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Failed);
        let check = &row.attempts[0].checks[0];
        assert_eq!(check.actual, Some(bundle));
        assert_eq!(check.expected.as_ref(), Some(&expected));
        native.observations[0].actual = expected;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.attempts[1].outcome, Passed);
        assert_eq!(row.attempts[0].outcome, Failed);
    }

    #[test]
    fn earlier_step_capture_is_scoped_to_one_attempt() {
        let (mut case, binding, mut row, mut native) = sample();
        case.steps[1].checks[0].expected = Some(json!({"$output":"read.key"}));
        native.captures.insert("read.key".into(), json!(403));
        native.capture_offsets.insert("read.key".into(), 0);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Passed);
        native.capture_offsets.insert("read.key".into(), 1);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert_eq!(row.attempts[1].checks[0].expected, None);
        native.captures.clear();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
    }

    #[test]
    fn a_property_pass_requires_generation_evidence() {
        let (mut case, mut binding, mut row, mut native) = sample();
        case.method = "property".into();
        case.parameters = serde_json::from_value(
            airstrike_methods::method("property")
                .unwrap()
                .example
                .clone(),
        )
        .unwrap();
        native.trials = 100;
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert_eq!(row.attempts[0].trials, 0);
        let evidence = json!({"generator":"bounded_int","actual":100,"replay":"seed 10"});
        case.steps[1].checks[0].expected = Some(evidence.clone());
        native.observations[0].actual = evidence.clone();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Unverified);
        assert_eq!(row.attempts[1].trials, 100);

        let mut invariant = case.steps[1].checks[0].clone();
        invariant.id = "positive".into();
        invariant.expected = Some(json!(true));
        case.steps[1].checks.push(invariant);
        case.failure_check = "positive".into();
        binding.check_ids.push("positive".into());
        let mut observed = native.observations[0].clone();
        observed.check_id = "positive".into();
        observed.actual = json!(true);
        native.observations.push(observed);
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        assert_eq!(row.outcome, Passed);

        // A manual entry cannot supply trial counts for a native invariant.
        case.steps[1].checks[0].manual_by = "reviewer".into();
        row.record(&case, Some(&binding), Some(&native), &[])
            .unwrap();
        let mut review = observation();
        review.attempt = 4;
        review.actual = evidence;
        row.observe(&case, review).unwrap();
        assert_eq!(row.outcome, Unverified);
        assert_eq!(row.attempts[3].trials, 0);
    }

    #[test]
    fn manual_check_cannot_round_a_large_integer_up_to_the_minimum() {
        let (mut case, _, mut row, _) = sample();
        let check = &mut case.steps[1].checks[0];
        check.manual_by = "reviewer".into();
        check.comparison = "ge".into();
        check.expected = Some(json!(9_007_199_254_740_993_u64));
        row.record(&case, None, None, &[]).unwrap();
        let mut value = observation();
        value.actual = json!(9_007_199_254_740_992_u64);
        row.observe(&case, value).unwrap();
        assert_eq!(row.outcome, Failed);
    }

    #[test]
    fn integer_order_and_tolerance_cover_both_ends_of_the_json_range() {
        for (low, high) in [
            (json!(i64::MIN), json!(i64::MIN + 1)),
            (json!(u64::MAX - 1), json!(u64::MAX)),
        ] {
            assert_eq!(compare("gt", &low, &high, None, None), Some(true));
            assert_eq!(compare("lt", &high, &low, None, None), Some(true));
            assert_eq!(compare("le", &low, &high, None, None), Some(false));
            assert_eq!(compare("eq", &low, &high, Some(0.5), None), Some(false));
            assert_eq!(compare("ne", &low, &high, Some(1.0), None), Some(false));
        }
        let outside = compare(
            "eq",
            &json!(-2),
            &json!(u64::MAX),
            Some(2_f64.powi(64)),
            None,
        );
        assert_eq!(outside, Some(false));
        assert_eq!(
            compare("ge", &json!(1.5), &json!(1), None, None),
            Some(false)
        );
    }

    #[test]
    fn manual_evidence_cannot_supply_a_missing_native_start() {
        let (mut case, binding, mut row, _) = sample();
        let mut review = case.steps[1].checks[0].clone();
        review.id = "review".into();
        review.manual_by = "reviewer".into();
        case.steps[1].checks[0].required = false;
        case.steps[1].checks.push(review);
        row.record(&case, Some(&binding), None, &[]).unwrap();
        row.attempts[0].reason = "Native start unknown".into();
        for (value, outcome) in [(403, Unverified), (200, Failed)] {
            let mut reviewed = row.clone();
            let mut manual = observation();
            manual.check_id = "review".into();
            manual.actual = json!(value);
            reviewed.observe(&case, manual.clone()).unwrap();
            let attempt = &reviewed.attempts[0];
            assert!(!attempt.started);
            assert_eq!(attempt.checks[1].manual, Some(manual));
            assert_eq!(reviewed.outcome, outcome);
            if outcome == Unverified {
                assert_eq!(reviewed.reason, "Native start unknown");
            }
        }
    }

    #[test]
    fn require_manual_judgment_and_preserve_original_observation() {
        let (mut case, _, mut row, _) = sample();
        row.native_id.clear();
        row.profile_id.clear();
        case.steps[1].checks[0].manual_by = "reviewer".into();
        case.steps[1].checks[0].comparison = "judgment".into();
        row.record(&case, None, None, &[]).unwrap();
        assert_eq!(row.outcome, Unverified);
        let mut wrong = observation();
        wrong.revision += 1;
        assert!(row.observe(&case, wrong).is_err());
        row.observe(&case, observation()).unwrap();
        assert_eq!(row.outcome, Passed);
        assert!(row.attempts[0].started);
        assert!(row.observe(&case, observation()).is_err());
        assert_eq!(compare("judgment", &json!(0), &json!(0), None, None), None);
    }
}
