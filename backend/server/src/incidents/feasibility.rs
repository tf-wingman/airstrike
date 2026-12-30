//! Evaluate a narrowly scoped recovery clone against a frozen receipt.
//! Only the Executor's own retry predicate can qualify it. No case is run.

use super::resources::affected;
use airstrike_core::execution::retry_permitted;
use airstrike_model::{
    Access, Incident, ObservationState, Plan, Program, ProgramKind, Run, State, Task, Trial,
};
use serde_json::json;

pub(super) fn explain(incident: &Incident, run: &Run, revision: i32) -> String {
    match candidate(incident, run, revision) {
        Err(reason) => format!("No automatic retry draft. {reason}"),
        Ok(program) => format!(
            "A single retry would have qualified before HTTP delivery. The Executor rejected simulated HTTP 200, HTTP 503 and uncertain delivery controls. This check cannot predict whether a retry would succeed.\nFor Target revision {revision}, review this inactive clone before adding it to programs. Activation requires a separate edit for future runs. Disable the clone to roll back.\n{}",
            json!(program)
        ),
    }
}

fn candidate(incident: &Incident, run: &Run, revision: i32) -> Result<Program, &'static str> {
    let job = affected(incident, run)
        .ok()
        .flatten()
        .ok_or("No matching job.")?;
    if job.quarantined || job.cutoff || job.held {
        return Err("Ownership or execution limits require independent verification.");
    }
    if job.status != State::Error || !run.status.terminal() {
        return Err("A settled execution error is required.");
    }
    if run.plan.revision != revision {
        return Err("The Target changed since this plan was accepted.");
    }
    let definition = &run.plan.definition;
    if definition
        .programs
        .iter()
        .any(|p| p.kind == ProgramKind::Recovery && p.active)
    {
        return Err("Review the active recovery procedure before changing its scope.");
    }
    let case = run
        .plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key)
        .and_then(|a| definition.cases.iter().find(|case| case.key == a.case))
        .ok_or("Missing test case identity.")?;
    let trial = job.trials.last().ok_or("No trial evidence.")?;
    let step = trial
        .attempts
        .last()
        .and_then(|a| a.observations.first())
        .and_then(|o| case.steps.iter().find(|step| step.key == o.step));
    if !step.is_some_and(|step| matches!(step.task, Task::Http { .. })) {
        return Err("This step has no supported proof of failed HTTP delivery.");
    }
    let draft = Program {
        origin: Some(airstrike_model::Origin::Inferred),
        key: format!("reconnect-{}", incident.id.simple()),
        name: format!("Reconnect once for {}", case.key),
        kind: ProgramKind::Recovery,
        parent: "recovery_procedure".into(),
        content: json!({"cases":[case.key],"max_retries":1}).to_string(),
        active: false,
    };
    let mut plan = run.plan.clone();
    plan.definition.programs.push(draft.clone());
    for active in [false, true] {
        plan.definition
            .programs
            .last_mut()
            .expect("appended clone")
            .active = active;
        crate::validate_edit(Access::Owner, definition, &plan.definition)
            .map_err(|_| "The clone conflicts with the existing Target definition.")?;
    }
    if !retry_permitted(&plan, &job.assignment_key, trial) {
        return Err("The recorded attempt fails the Executor's safe retry checks.");
    }
    if !controls_rejected(&plan, &job.assignment_key, trial) {
        return Err("A simulated control incorrectly qualified for retry.");
    }
    Ok(draft)
}

fn controls_rejected(plan: &Plan, assignment: &str, trial: &Trial) -> bool {
    [
        (ObservationState::Completed, Some(200)),
        (ObservationState::Error, Some(503)),
        (ObservationState::Uncertain, None),
    ]
    .into_iter()
    .all(|(state, status)| {
        let mut control = trial.clone();
        let [attempt] = control.attempts.as_mut_slice() else {
            return false;
        };
        let [receipt] = attempt.observations.as_mut_slice() else {
            return false;
        };
        if state == ObservationState::Completed {
            attempt.status = State::Finished;
        }
        receipt.state = state;
        receipt.http_status = status;
        receipt.data = serde_json::Value::Null;
        !retry_permitted(plan, assignment, &control)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Task;

    fn disconnected() -> (Incident, Run) {
        let run: Run = serde_json::from_value(json!({
            "status":"error",
            "plan":{
                "revision":3,
                "definition":{
                    "hosts":[{"key":"test","name":"Local","binding":"local","test":true}],
                    "actions":[{"key":"read","name":"Read"}],
                    "behaviors":[{"key":"response","name":"OK","action":"read","check":{"field":"http_status","value":"200"}}],
                    "cases":[{"key":"health","name":"Health","steps":[{
                        "key":"first","action":"read","behaviors":["response"],
                        "task":{"kind":"http","url":"https://example.com/health","method":"GET"}
                    }]}]
                },
                "assignments":[{"key":"selected","case":"health"}]
            },
            "jobs":[{"assignment_key":"selected","status":"error","trials":[{
                "attempts":[{"status":"error","observations":[{
                    "step":"first","state":"error","data":{"transport":"not_connected"}
                }]}]
            }]}]
        })).unwrap();
        let issue = Incident {
            job_id: Some(run.jobs[0].id),
            ..Default::default()
        };
        (issue, run)
    }

    #[test]
    fn a_draft_is_inactive_preserves_the_plan_and_cannot_overwrite_an_existing_clone() {
        let (issue, mut run) = disconnected();
        let original = run.clone();
        let draft = candidate(&issue, &run, 3).unwrap();
        assert_eq!(run, original);
        assert!(!draft.active);
        assert_eq!(draft.parent, "recovery_procedure");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&draft.content).unwrap(),
            json!({"cases":["health"],"max_retries":1})
        );
        assert!(candidate(&issue, &run, 4).is_err());
        run.plan.definition.programs.push(draft);
        assert!(candidate(&issue, &run, 3).is_err());
        let existing = &mut run.plan.definition.programs[0];
        existing.key = "manual".into();
        existing.active = true;
        assert!(candidate(&issue, &run, 3).is_err());
    }

    #[test]
    fn an_observed_response_an_unsafe_method_or_unknown_ownership_precludes_a_draft() {
        let (issue, mut run) = disconnected();
        run.jobs[0].quarantined = true;
        assert!(candidate(&issue, &run, 3).is_err());
        run.jobs[0].quarantined = false;
        run.jobs[0].trials[0].attempts[0].observations[0].http_status = Some(503);
        assert!(candidate(&issue, &run, 3).is_err());
        run.jobs[0].trials[0].attempts[0].observations[0].http_status = None;
        let Task::Http { method, .. } = &mut run.plan.definition.cases[0].steps[0].task else {
            unreachable!()
        };
        *method = "POST".into();
        assert!(candidate(&issue, &run, 3).is_err());
    }
}
