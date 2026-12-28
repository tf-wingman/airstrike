//! Convert a redacted worker receipt without interpreting the product verdict.

use crate::artifacts::ArtifactStore;
use airstrike_core::{execution::Work, programs};
use airstrike_model::{Definition, Observation, ObservationState, Step};
use airstrike_storage::Scope;
use airstrike_workers::{Outcome, OutcomeState, WorkerFile};
use chrono::Utc;

pub(super) fn unpack(step: &str, outcome: Outcome) -> (Observation, Vec<WorkerFile>) {
    let observation = Observation {
        step: step.into(),
        state: match outcome.state {
            OutcomeState::Completed => ObservationState::Completed,
            OutcomeState::Blocked => ObservationState::Blocked,
            OutcomeState::Error => ObservationState::Error,
            OutcomeState::Aborted => ObservationState::Aborted,
            OutcomeState::Uncertain => ObservationState::Uncertain,
        },
        exit_code: outcome.exit_code,
        stdout: outcome.stdout,
        stderr: outcome.stderr,
        http_status: outcome.http_status,
        data: outcome.data,
        message: outcome.message,
        duration_ms: outcome.duration_ms,
        observed_at: Utc::now(),
        ..Default::default()
    };
    // Register attachments separately before storing their public references.
    (observation, outcome.files)
}

pub(super) fn evidence_error(observation: &mut Observation, reason: &str) {
    if observation.state == ObservationState::Completed {
        observation.state = ObservationState::Error;
    }
    // In particular, losing an attachment cannot clear an uncertain outcome.
    if !observation.message.is_empty() {
        observation.message.push_str(". ");
    }
    observation.message.push_str(reason);
}

pub(super) async fn attach(
    artifacts: &ArtifactStore,
    scope: &Scope,
    work: &Work,
    observation: &mut Observation,
    file: WorkerFile,
) {
    match artifacts
        .put(scope, work.run_id, work.job_id, work.attempt_id, file)
        .await
    {
        Ok(artifact) => observation.files.push(artifact),
        Err(_) => evidence_error(observation, "Attachment storage or verification failed"),
    }
}

/// Apply extensions pinned in the accepted plan. Invalid data must neither
/// supply a passing sample nor prevent the database from recording the error.
pub(super) fn process(definition: &Definition, step: &Step, obs: &mut Observation) {
    if obs.step != step.key {
        obs.step.clone_from(&step.key);
        obs.state = ObservationState::Uncertain;
        evidence_error(obs, "Received the wrong step identity");
    }
    if !programs::valid_data(&obs.data) {
        obs.data = serde_json::Value::Null;
        evidence_error(obs, "Invalid or deeply nested structured evidence");
    }
    let mut invalid_text = false;
    for text in [&mut obs.stdout, &mut obs.stderr, &mut obs.message] {
        if text.contains('\0') {
            *text = text.replace('\0', "�");
            invalid_text = true;
        }
    }
    if invalid_text {
        evidence_error(obs, "Null character in text evidence");
    }
    if let Err(reason) =
        programs::collect(definition, obs).and_then(|()| programs::parse(definition, step, obs))
    {
        evidence_error(obs, &reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_evidence_is_recordable_but_cannot_pass() {
        let mut obs = Observation {
            stdout: "ok\0".into(),
            data: serde_json::json!({"bad\0key": "value"}),
            ..Default::default()
        };
        process(&Definition::default(), &Step::default(), &mut obs);
        assert_eq!(obs.state, ObservationState::Error);
        assert!(!obs.stdout.contains('\0'));
        assert!(obs.data.is_null());
    }

    #[test]
    fn processing_a_failed_parser_preserves_raw_observations() {
        let step = Step {
            parser: "unavailable".into(),
            ..Default::default()
        };
        let mut obs = Observation {
            stdout: "ok".into(),
            ..Default::default()
        };
        process(&Definition::default(), &step, &mut obs);
        assert_eq!(obs.state, ObservationState::Error);
        assert_eq!(obs.stdout, "ok");
        assert!(obs.message.contains("parser"));
    }

    #[test]
    fn a_product_refusal_is_evidence_and_attachments_stay_out_of_line() {
        let mut outcome = Outcome::completed();
        outcome.exit_code = Some(1);
        outcome.http_status = Some(409);
        outcome.stderr = "already exists".into();
        outcome.files.push(WorkerFile {
            name: "proof.png".into(),
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        });
        let (mut observation, files) = unpack("create", outcome);
        assert_eq!(observation.step, "create");
        assert_eq!(observation.state, ObservationState::Completed);
        assert_eq!(observation.exit_code, Some(1));
        assert_eq!(observation.http_status, Some(409));
        assert_eq!(observation.stderr, "already exists");
        assert!(observation.files.is_empty());
        assert_eq!(files[0].data, [1, 2, 3]);
        evidence_error(&mut observation, "Attachment unavailable");
        assert_eq!(observation.state, ObservationState::Error);
        assert_eq!(observation.stderr, "already exists");
    }

    #[test]
    fn evidence_failures_cannot_erase_uncertain_effects() {
        let (mut observation, _) = unpack("request", Outcome::uncertain("Lost connection"));
        evidence_error(&mut observation, "Collector failed");
        assert_eq!(observation.state, ObservationState::Uncertain);
        assert_eq!(observation.message, "Lost connection. Collector failed");
    }
}
