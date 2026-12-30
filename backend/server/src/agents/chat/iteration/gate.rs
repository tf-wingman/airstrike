//! One opt-in follow-up may add assertions to already exercised steps.

use std::collections::{BTreeMap, BTreeSet};

use airstrike_core::{evaluator, planner};
use airstrike_model::{
    Comparison, Definition, Expectation, Field, Labels, Matcher, ObservationState, Origin,
    PlannedCheck, Run, State, digest,
};

/// A finished run can still contain an aborted job, skipped observations,
/// failed recovery attempts or a threshold masking an unresolved assertion.
pub(super) fn reviewable(run: &Run) -> bool {
    if run.status != State::Finished
        || run.parent_run_id.is_some()
        || run.started_at.is_none()
        || run.finished_at.is_none()
        || run.plan.truncated
        || run.jobs.is_empty()
        || run.jobs.len() != run.plan.assignments.len()
        || !run.assessment.verdict.evaluated()
        || run.assessment.checks.is_empty()
        || !run.assessment.checks.iter().all(|c| c.verdict.evaluated())
    {
        return false;
    }
    // A review cannot propose a legal change to manually owned cases.
    let inferred: BTreeSet<_> = run
        .plan
        .definition
        .cases
        .iter()
        .filter(|case| case.origin == Origin::Inferred)
        .map(|case| &case.key)
        .collect();
    if !run
        .plan
        .assignments
        .iter()
        .any(|a| !a.checks.is_empty() && inferred.contains(&a.case))
    {
        return false;
    }
    let mut roster: BTreeMap<_, _> = run
        .plan
        .assignments
        .iter()
        .map(|a| (&a.key, a.trials as usize))
        .collect();
    run.jobs.iter().all(|job| {
        job.status == State::Finished
            && !job.held
            && !job.cutoff
            && !job.quarantined
            && !job.trials.is_empty()
            && roster.remove(&job.assignment_key) == Some(job.trials.len())
            && job.trials.iter().all(|trial| {
                let [attempt] = trial.attempts.as_slice() else {
                    return false;
                };
                attempt.status == State::Finished
                    && attempt.ordinal == 1
                    && attempt.finished_at.is_some()
                    && !attempt.observations.is_empty()
                    && attempt.observations.iter().all(|o| {
                        o.state == ObservationState::Completed
                            && o.grades.iter().all(|g| g.verdict.evaluated())
                            && (o.exit_code.is_some()
                                || o.http_status.is_some()
                                || !o.stdout.is_empty()
                                || !o.stderr.is_empty()
                                || !o.data.is_null()
                                || !o.files.is_empty())
                    })
            })
    }) && evaluator::replay(run).is_ok()
}

const SCOPE: &str =
    "The follow-up must preserve the first run's scope, steps and existing assertions.";
const NEW_CHECK: &str =
    "Add a distinct deterministic assertion to a step that already has a selected assertion.";
type Reference<'a> = (&'a str, &'a str, &'a str);

/// Compare complete definitions after projecting only the permitted edits.
/// The authoring merge keeps existing rows in place and appends new ones.
fn extensions<'a>(
    old: &Definition,
    new: &'a Definition,
) -> Result<BTreeSet<Reference<'a>>, String> {
    let added = new
        .behaviors
        .strip_prefix(old.behaviors.as_slice())
        .ok_or(SCOPE)?;
    if added.is_empty()
        || added.iter().any(|b| {
            b.origin != Origin::Inferred
                || !matches!(b.expectation, Expectation::Allow | Expectation::Refuse)
                || matches!(b.check.field, Field::Grade | Field::Status)
                || (b.check.comparison == Comparison::Exists && b.check.field != Field::Json)
        })
    {
        return Err(NEW_CHECK.into());
    }
    let keys: BTreeSet<_> = added.iter().map(|b| &b.key).collect();
    let mut missing = keys.clone();
    let mut declared = BTreeSet::new();
    let mut expected = old.clone();
    expected.behaviors.extend_from_slice(added);
    for (case, proposal) in expected.cases.iter_mut().zip(&new.cases) {
        if case.origin != Origin::Inferred {
            continue;
        }
        for (step, updated) in case.steps.iter_mut().zip(&proposal.steps) {
            for key in updated
                .behaviors
                .strip_prefix(step.behaviors.as_slice())
                .ok_or(SCOPE)?
            {
                if !keys.contains(key) {
                    return Err(SCOPE.into());
                }
                step.behaviors.push(key.clone());
                missing.remove(key);
                declared.insert((proposal.key.as_str(), updated.key.as_str(), key.as_str()));
            }
        }
    }
    if expected != *new || !missing.is_empty() {
        return Err(SCOPE.into());
    }
    Ok(declared)
}

/// Compare the actual predicate for this assignment. Names, descriptions and
/// configuration placeholders are not evidence of another assertion.
fn predicate(step: &str, m: &Matcher, config: &Labels) -> Result<String, String> {
    let field = if m.field == Field::Body {
        Field::Stdout
    } else {
        m.field
    };
    let mut value = match m.comparison {
        Comparison::Exists => String::new(),
        Comparison::Matches => m.value.clone(),
        _ if field == Field::Grade => String::new(),
        _ => planner::expand_text(&m.value, config)?,
    };
    let numeric = matches!(
        m.comparison,
        Comparison::LessOrEqual | Comparison::GreaterOrEqual
    ) || (matches!(
        field,
        Field::ExitCode | Field::HttpStatus | Field::DurationMs
    ) && matches!(m.comparison, Comparison::Equals | Comparison::NotEquals));
    if numeric {
        value = match value.trim().parse::<i128>() {
            Ok(n) => n.to_string(),
            Err(_) => value
                .trim()
                .parse::<f64>()
                .map_err(|_| NEW_CHECK)?
                .to_string(),
        };
    }
    Ok(digest(&(step, field, &m.pointer, m.comparison, value)))
}

/// Assertion digests include the entire test case, so adding a sibling assertion changes
/// them. Preserve stable identities and the original declarations instead.
fn identity(c: &PlannedCheck) -> (&str, &str, &str, &str) {
    (&c.key, &c.step, &c.behavior, &c.obligation)
}

/// Both plans come from the server preview. The caller already verified the
/// first run's receipts and rechecked the actor's launch authority.
pub(super) fn improvement(previous: &Run, next: &Run) -> Result<(), String> {
    let (old, new) = (&previous.plan, &next.plan);
    if next.parent_run_id != Some(previous.id)
        || next.id == previous.id
        || next.status != State::Queued
        || previous.target_id != next.target_id
        || old.target_id != new.target_id
        || next.target_id != new.target_id
        || old.revision.checked_add(1) != Some(new.revision)
        || old.source != new.source
        || old.source_revision != new.source_revision
        || old.compiler != new.compiler
        || old.scope != new.scope
        || new.truncated
        || old.assignments.len() != new.assignments.len()
    {
        return Err(SCOPE.into());
    }
    let declared = extensions(&old.definition, &new.definition)?;
    let mut selected = BTreeSet::new();
    let cases: BTreeMap<_, _> = old
        .definition
        .cases
        .iter()
        .zip(&new.definition.cases)
        .map(|(a, b)| (&a.key, (a, b)))
        .collect();
    let checks: BTreeMap<_, _> = new
        .definition
        .behaviors
        .iter()
        .map(|b| (&b.key, &b.check))
        .collect();
    for (before, after) in old.assignments.iter().zip(&new.assignments) {
        let (first, second) = cases.get(&before.case).ok_or(SCOPE)?;
        if before.key != after.key
            || before.case != after.case
            || before.config != after.config
            || before.hosts != after.hosts
            || before.build_hosts != after.build_hosts
            || before.requires != after.requires
            || before.trials != after.trials
            || before.min_pass != after.min_pass
            || !after.blocked.is_empty()
            || planner::active_steps(before, first) != planner::active_steps(after, second)
        {
            return Err(SCOPE.into());
        }
        let mut preserved: BTreeSet<_> = before.checks.iter().map(identity).collect();
        // The first assertion on a procedural step would replace the evaluator's
        // implicit success rule for supplying prerequisite state.
        let checked: BTreeSet<_> = before.checks.iter().map(|c| &c.step).collect();
        let mut seen = BTreeSet::new();
        for c in &before.checks {
            seen.insert(predicate(
                &c.step,
                checks.get(&c.behavior).ok_or(SCOPE)?,
                &before.config,
            )?);
        }
        for c in &after.checks {
            if preserved.remove(&identity(c)) {
                continue;
            }
            let reference = (after.case.as_str(), c.step.as_str(), c.behavior.as_str());
            if !checked.contains(&c.step)
                || !declared.contains(&reference)
                || !seen.insert(predicate(
                    &c.step,
                    checks.get(&c.behavior).ok_or(SCOPE)?,
                    &after.config,
                )?)
            {
                return Err(NEW_CHECK.into());
            }
            selected.insert(reference);
        }
        if !preserved.is_empty() {
            return Err(SCOPE.into());
        }
    }
    if selected.is_empty() || selected != declared {
        return Err(NEW_CHECK.into());
    }
    if !evaluator::can_evaluate(previous, new) {
        return Err(
            "The first run lacks the evidence needed to evaluate the proposed assertions.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_core::{execution, planner};
    use airstrike_model::{Observation, TargetDetail, Task};
    use serde_json::json;
    use uuid::Uuid;

    fn detail() -> TargetDetail {
        serde_json::from_value(json!({
            "target":{"id":Uuid::now_v7(),"revision":1},
            "definition":{
                "hosts":[{"key":"test","binding":"local","test":true}],
                "actions":[{"key":"open"}],
                "behaviors":[{"key":"accepted","action":"open",
                    "check":{"field":"http_status","value":"200"}}],
                "cases":[{"key":"home","origin":"inferred","steps":[{
                    "key":"read","action":"open","behaviors":["accepted"],
                    "task":{"kind":"http","url":"https://example.org"}
                }]}]
            }
        }))
        .unwrap()
    }

    fn prepare(detail: &TargetDetail) -> Run {
        let plan = planner::compile(detail, &Default::default()).unwrap();
        execution::create(plan, "Coordinator").unwrap()
    }

    fn finished(target: &TargetDetail, status: u16) -> Run {
        let mut run = prepare(target);
        while let Some(work) = execution::admit(&mut run, &[]).unwrap() {
            let receipt = Observation {
                step: work.step.key.clone(),
                http_status: Some(status),
                stdout: "Welcome".into(),
                ..Default::default()
            };
            execution::record(&mut run, &work, receipt).unwrap();
        }
        run
    }

    fn child(parent: &Run, step: usize) -> Run {
        let mut target = detail();
        target.target.id = parent.target_id;
        target.target.revision = parent.plan.revision + 1;
        let d = &mut target.definition;
        *d = parent.plan.definition.clone();
        d.behaviors.push(
            serde_json::from_value(json!({
                "key":"greeting","action":"open","origin":"inferred","source":"Page heading",
                "check":{"field":"body","comparison":"contains","value":"Welcome"}
            }))
            .unwrap(),
        );
        d.cases[0].steps[step].behaviors.push("greeting".into());
        let mut run = prepare(&target);
        run.parent_run_id = Some(parent.id);
        run
    }

    #[test]
    fn an_extra_assertion_can_change_case_digests_but_nothing_else() {
        let first = finished(&detail(), 500);
        let next = child(&first, 0);
        improvement(&first, &next).unwrap();
        for edit in [
            |r: &mut Run| r.parent_run_id = None,
            |r: &mut Run| r.plan.scope.host = "different".into(),
            |r: &mut Run| r.plan.definition.hosts[0].binding = "other".into(),
            |r: &mut Run| r.plan.definition.programs.push(Default::default()),
            |r: &mut Run| r.plan.definition.cases[0].steps.push(Default::default()),
            |r: &mut Run| {
                if let Task::Http { url, .. } = &mut r.plan.definition.cases[0].steps[0].task {
                    url.push_str("/other");
                }
            },
            |r: &mut Run| r.plan.definition.behaviors[0].check.value = "500".into(),
            |r: &mut Run| r.plan.definition.behaviors[1].check.field = Field::Grade,
            |r: &mut Run| {
                r.plan.definition.behaviors[1].check = Matcher {
                    field: Field::HttpStatus,
                    value: "0200".into(),
                    ..Default::default()
                }
            },
            |r: &mut Run| r.plan.assignments[0].min_pass = 0,
            |r: &mut Run| {
                r.plan.assignments[0]
                    .checks
                    .retain(|c| c.behavior != "accepted")
            },
            |r: &mut Run| {
                r.plan.assignments[0]
                    .checks
                    .retain(|c| c.behavior != "greeting")
            },
        ] {
            let mut altered = next.clone();
            edit(&mut altered);
            assert!(improvement(&first, &altered).is_err());
        }
    }

    #[test]
    fn a_new_check_can_expose_a_failure_but_must_have_observable_evidence() {
        let first = finished(&detail(), 200);
        let mut next = child(&first, 0);
        next.plan.definition.behaviors[1].check.value = "Missing heading".into();
        assert!(improvement(&first, &next).is_ok());
        next.plan.definition.behaviors[1].check = Matcher {
            field: Field::ExitCode,
            value: "0".into(),
            ..Default::default()
        };
        assert!(improvement(&first, &next).unwrap_err().contains("evidence"));
    }

    #[test]
    fn a_dormant_operation_cannot_be_activated_by_a_new_assertion() {
        let mut target = detail();
        let d = &mut target.definition;
        let mut skipped = d.behaviors[0].clone();
        skipped.key = "skipped".into();
        skipped.expectation = Expectation::NotApplicable;
        d.behaviors.push(skipped);
        let mut dormant = d.cases[0].steps[0].clone();
        dormant.key = "another".into();
        dormant.behaviors = vec!["skipped".into()];
        d.cases[0].steps.push(dormant);
        let parent = finished(&target, 200);
        assert!(improvement(&parent, &child(&parent, 1)).is_err());
    }

    #[test]
    fn a_procedural_prerequisite_keeps_its_implicit_success_rule() {
        let mut target = detail();
        let steps = &mut target.definition.cases[0].steps;
        let mut setup = steps[0].clone();
        setup.key = "setup".into();
        setup.behaviors.clear();
        steps[0].requires.push(setup.key.clone());
        steps.insert(0, setup);
        let parent = finished(&target, 200);
        assert!(improvement(&parent, &child(&parent, 1)).is_ok());
        assert!(improvement(&parent, &child(&parent, 0)).is_err());
    }

    #[test]
    fn skip_the_review_turn_when_no_selected_case_is_editable() {
        let mut target = detail();
        for origin in [Origin::Manual, Origin::Approved] {
            target.definition.cases[0].origin = origin;
            assert!(!reviewable(&finished(&target, 200)));
        }
    }

    #[test]
    fn aliases_and_expanded_operands_do_not_create_new_checks() {
        let config = Labels::from([("word".into(), "Welcome".into())]);
        let direct = Matcher {
            field: Field::Stdout,
            value: "Welcome".into(),
            ..Default::default()
        };
        let alias = Matcher {
            field: Field::Body,
            value: "{{word}}".into(),
            ..Default::default()
        };
        assert_eq!(
            predicate("read", &direct, &config).unwrap(),
            predicate("read", &alias, &config).unwrap()
        );
    }

    #[test]
    fn a_product_failure_is_reviewable_but_a_partial_or_recovered_run_is_not() {
        assert!(reviewable(&finished(&detail(), 200)));
        let run = finished(&detail(), 500);
        assert!(reviewable(&run));
        for edit in [
            |r: &mut Run| r.parent_run_id = Some(Uuid::now_v7()),
            |r: &mut Run| r.jobs[0].held = true,
            |r: &mut Run| r.jobs[0].quarantined = true,
            |r: &mut Run| r.jobs[0].cutoff = true,
            |r: &mut Run| r.jobs[0].status = State::Aborted,
            |r: &mut Run| r.jobs[0].trials[0].attempts[0].observations.clear(),
            |r: &mut Run| {
                r.jobs[0].trials[0].attempts[0].observations[0].state = ObservationState::Uncertain
            },
            |r: &mut Run| {
                r.jobs[0].trials[0].attempts[0].observations[0].state = ObservationState::Blocked
            },
            |r: &mut Run| r.jobs[0].trials[0].attempts.insert(0, Default::default()),
            |r: &mut Run| r.assessment.checks.clear(),
            |r: &mut Run| r.assessment.digest.clear(),
        ] {
            let mut invalid = run.clone();
            edit(&mut invalid);
            assert!(!reviewable(&invalid));
        }
    }
}
