//! Reference judgments compare human decisions with a frozen Judge response.
//! They never replace a check, change a verdict or cause another trial.
use super::*;
use chrono::{DateTime, Utc};
use uuid::Uuid;

record!(ReferenceInput {
    assessment_digest: String, key: String, trial_id: Uuid, attempt_id: Uuid,
    verdict: Verdict, reason: String, previous_id: Option<Uuid>
});
record!(JudgeReference {
    id: Uuid, target_id: Uuid, run_id: Uuid, reviewer_id: Uuid,
    assessment_digest: String, key: String, trial_id: Uuid, attempt_id: Uuid,
    verdict: Verdict, reason: String, previous_id: Option<Uuid>, created_at: DateTime<Utc>
});
record!(Calibration {
    target_id: Uuid, run_id: Uuid, assessment_digest: String,
    groups: Vec<CalibrationGroup>, references: Vec<JudgeReference>
});
record!(CalibrationGroup {
    behavior: String,
    judge: String,
    provider: Provider,
    model: String,
    effort: String,
    rubric_digest: String,
    eligible: u32,
    unavailable: u32,
    abstentions: u32,
    reviewed: u32,
    reference_pass: u32,
    reference_fail: u32,
    reference_inconclusive: u32,
    agreements: u32,
    false_accepts: u32,
    false_rejects: u32,
    reviewed_abstentions: u32
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_cannot_set_reviewer_identity_or_forge_an_official_grade() {
        for field in [
            "reviewer_id",
            "created_at",
            "provisional",
            "target_id",
            "run_id",
            "id",
        ] {
            let mut request = serde_json::to_value(ReferenceInput::default()).unwrap();
            request[field] = serde_json::Value::Null;
            assert!(serde_json::from_value::<ReferenceInput>(request).is_err());
        }
    }
}
