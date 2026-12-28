use super::*;
use crate::evaluator::{replay, scenarios::execute};
use Verdict::{Blocked, Fail, Inconclusive, Pass};
use uuid::Uuid;

fn graded() -> Run {
    let mut definition: Definition =
        serde_json::from_str(include_str!("../../../../../examples/refund-reply.json")).unwrap();
    let mut results = [Pass, Fail, Inconclusive, Pass, Fail, Pass, Blocked].into_iter();
    definition.cases[0].trials = results.len() as u32;
    execute(definition, LaunchScope::default(), |_, _| Observation {
        stdout: "Your refund is under review".into(),
        grades: vec![Grade {
            behavior: "promise".into(),
            agent: "refund-review".into(),
            model: "gpt-6.1-sol".into(),
            effort: "high".into(),
            verdict: results.next().unwrap(),
            reason: "Sample decision".into(),
            citations: vec!["stdout".into()],
            provisional: true,
        }],
        ..Default::default()
    })
}

fn reference(run: &Run, check: &CheckResult, verdict: Verdict) -> JudgeReference {
    JudgeReference {
        id: Uuid::now_v7(),
        target_id: run.target_id,
        run_id: run.id,
        assessment_digest: run.assessment.digest.clone(),
        key: check.key.clone(),
        trial_id: check.trial_id,
        attempt_id: check.attempt_id.unwrap(),
        verdict,
        reason: "Held-out human label".into(),
        ..Default::default()
    }
}

#[test]
fn calibration_preserves_trial_identity_and_canonical_results() {
    let run = graded();
    let checks = run
        .assessment
        .checks
        .iter()
        .filter(|c| c.behavior == "promise");
    let votes = checks
        .zip([Fail, Pass, Fail, Pass, Inconclusive])
        .map(|(c, verdict)| reference(&run, c, verdict))
        .collect::<Vec<_>>();
    let report = calibration(&run, votes.clone()).unwrap();
    assert_eq!(report.groups.len(), 1);
    let g = &report.groups[0];
    assert_eq!(
        (g.eligible, g.reviewed, g.unavailable, g.abstentions),
        (6, 5, 1, 1)
    );
    assert_eq!(
        (g.reference_pass, g.reference_fail, g.reference_inconclusive),
        (2, 2, 1)
    );
    assert_eq!(
        (
            g.agreements,
            g.false_accepts,
            g.false_rejects,
            g.reviewed_abstentions
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(g.model, "gpt-6.1-sol");
    assert_eq!(replay(&run).unwrap(), run.assessment);
    let duplicate = votes[0].clone();
    assert!(calibration(&run, vec![duplicate.clone(), duplicate.clone()]).is_err());
    let mut foreign = duplicate;
    foreign.run_id = Uuid::now_v7();
    assert!(calibration(&run, vec![foreign]).is_err());
}

#[test]
fn reject_exact_checks_blockers_stale_bindings_and_missing_reasons() {
    let run = graded();
    for check in &run.assessment.checks {
        let mut input = ReferenceInput {
            assessment_digest: run.assessment.digest.clone(),
            key: check.key.clone(),
            trial_id: check.trial_id,
            attempt_id: check.attempt_id.unwrap(),
            verdict: Fail,
            reason: "The date implies a promise".into(),
            ..Default::default()
        };
        let can_review = check.behavior == "promise" && check.verdict != Blocked;
        assert_eq!(validate_reference(&run, &input).is_ok(), can_review);
        if can_review {
            input.attempt_id = Uuid::now_v7();
            assert!(validate_reference(&run, &input).is_err());
            input.attempt_id = check.attempt_id.unwrap();
            input.verdict = Blocked;
            assert!(validate_reference(&run, &input).is_err());
            input.verdict = Pass;
            input.reason = " ".into();
            assert!(validate_reference(&run, &input).is_err());
            input.reason = "ø".repeat(513);
            assert!(validate_reference(&run, &input).is_err());
        }
    }
    let mut active = run;
    active.status = State::Running;
    assert!(calibration(&active, Vec::new()).is_err());
}
