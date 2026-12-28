//! Convert a redacted worker receipt without interpreting the product verdict.

use airstrike_model::{Observation, ObservationState};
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

#[cfg(test)]
mod tests {
    use super::*;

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
