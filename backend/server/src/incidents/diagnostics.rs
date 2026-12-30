//! Bounded incident evidence. Keep scripts, credentials, file bytes and raw
//! worker streams out of provider prompts.

use super::resources::affected;
use crate::agents::sanitize;
use airstrike_core::programs::retry_limit;
use airstrike_model::{Incident, LogPage, Run};
use airstrike_storage::Result;
use serde_json::{Value, json};

pub(super) fn excerpt(value: &str, bytes: usize) -> String {
    let mut clean = sanitize(value);
    if clean.len() > bytes {
        clean.truncate(clean.floor_char_boundary(bytes));
        clean.push('…');
    }
    clean
}

pub(super) fn diagnosis(incident: &Incident, run: &Run) -> Result<String> {
    let Some(job) = affected(incident, run)? else {
        return Ok(format!(
            "Run {}. {} jobs. No specific job identified.",
            run.id,
            run.jobs.len()
        ));
    };
    let assignment = run
        .plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key);
    let case = assignment.map(|a| a.case.as_str()).unwrap_or("unknown");
    let checks = assignment.map_or(0, |a| a.checks.len());
    let retries: usize = job
        .trials
        .iter()
        .map(|trial| trial.attempts.len().saturating_sub(1))
        .sum();
    let limit = retry_limit(&run.plan.definition, case);
    let release = if job.quarantined {
        "Quarantine active at cutoff. Verify the original activity stopped before release."
    } else {
        "No quarantine recorded at cutoff."
    };
    Ok(format!(
        "Test case {case}. Job {}. Planned assertions {checks}. Retries {retries}. Trials {}. Safe retry limit per trial {limit}. {release}",
        job.status,
        job.trials.len()
    ))
}

pub(super) fn receipts(incident: &Incident, run: &Run, logs: &LogPage) -> Result<Value> {
    let job = affected(incident, run)?;
    let mut attempts = vec![];
    for trial in job.into_iter().flat_map(|j| j.trials.iter().rev()) {
        for a in trial.attempts.iter().rev().take(6 - attempts.len()) {
            let mut observations = vec![];
            for o in a.observations.iter().rev().take(6) {
                observations.push(json!({
                    "step": o.step, "outcome": o.state, "exit": o.exit_code,
                    "http": o.http_status, "at": o.observed_at, "message": excerpt(&o.message, 384),
                }));
            }
            attempts.push(json!({
                "trial": trial.id, "attempt": a.id, "status": a.status,
                "reason": excerpt(&a.reason, 384), "observations": observations,
            }));
        }
    }
    let mut events = vec![];
    for e in logs
        .entries
        .iter()
        .filter(|e| {
            e.run_id == incident.run_id && e.job_id == incident.job_id && e.source == "executor"
        })
        .take(16)
    {
        events.push(json!({
            "sequence": e.sequence, "attempt": e.attempt_id, "step": e.step_key,
            "at": e.observed_at, "event": excerpt(&e.message, 256),
        }));
    }
    Ok(json!({
        "run": run.id, "plan": run.plan.digest, "job": incident.job_id,
        "latest_attempts": attempts, "executor_event_sample": events,
        "more_executor_events": logs.more,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, Attempt, Job, LogEntry, Observation, Trial};

    #[test]
    fn context_omits_raw_worker_content_and_redacts_managed_messages() {
        let mut run = Run::default();
        run.plan.assignments.push(Assignment {
            case: "read".into(),
            ..Default::default()
        });
        run.jobs.push(Job {
            trials: vec![Trial {
                attempts: vec![
                    Attempt {
                        observations: vec![Observation {
                            stdout: "private output".into(),
                            stderr: "private output".into(),
                            message: "password=sensitive".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    };
                    2
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        let incident = Incident {
            job_id: Some(run.jobs[0].id),
            ..Default::default()
        };
        let mut logs = LogPage {
            more: true,
            ..Default::default()
        };
        for (source, text, job_id) in [
            ("stdout", "private", incident.job_id),
            ("executor", "private", None),
            ("executor", "attempt opened", incident.job_id),
        ] {
            logs.entries.push(LogEntry {
                source: source.into(),
                message: text.into(),
                job_id,
                ..Default::default()
            });
        }
        let facts = receipts(&incident, &run, &logs).unwrap();
        assert_eq!(facts["more_executor_events"], true);
        let payload = facts.to_string();
        assert!(!payload.contains("private"));
        assert!(!payload.contains("sensitive"));
        assert!(payload.contains("attempt opened"));
        let note = diagnosis(&incident, &run).unwrap();
        assert!(note.contains("Test case read") && note.contains("Planned assertions 0"));
        assert!(note.contains("Retries 1"));
        assert!(note.contains("Safe retry limit per trial 0"));
        assert_eq!(excerpt("😀abc", 3), "…");
    }
}
