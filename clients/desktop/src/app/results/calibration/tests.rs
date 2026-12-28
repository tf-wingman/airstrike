use super::*;

fn example() -> (Run, Calibration) {
    let mut run = Run {
        id: Uuid::new_v4(),
        target_id: Uuid::new_v4(),
        status: State::Finished,
        ..Default::default()
    };
    run.assessment.digest = "frozen".into();
    let mut report = Calibration {
        target_id: run.target_id,
        run_id: run.id,
        assessment_digest: run.assessment.digest.clone(),
        ..Default::default()
    };
    for verdict in [Verdict::Pass, Verdict::Fail, Verdict::Inconclusive] {
        let mut reference = JudgeReference {
            id: Uuid::new_v4(),
            target_id: run.target_id,
            run_id: run.id,
            assessment_digest: report.assessment_digest.clone(),
            key: "same-check".into(),
            trial_id: Uuid::new_v4(),
            attempt_id: Uuid::new_v4(),
            ..Default::default()
        };
        run.assessment.checks.push(CheckResult {
            behavior: "relevance".into(),
            key: reference.key.clone(),
            trial_id: reference.trial_id,
            attempt_id: Some(reference.attempt_id),
            provisional: true,
            verdict,
            ..Default::default()
        });
        if verdict != Verdict::Inconclusive {
            reference.verdict = verdict;
            report.references.push(reference);
        }
    }
    (run, report)
}

#[test]
fn deterministic_unavailable_and_in_flight_checks_have_no_review() {
    let (mut run, _) = example();
    assert!(available(&run));
    run.status = State::Running;
    assert!(!available(&run));
    run.status = State::Finished;
    assert!(run.assessment.checks.iter().all(reviewable));
    run.assessment.checks[0].provisional = false;
    run.assessment.checks[1].attempt_id = None;
    run.assessment.checks[2].verdict = Verdict::Error;
    assert!(!available(&run));
}

#[test]
fn references_match_the_exact_run_assessment_trial_and_attempt() {
    let (run, report) = example();
    let view = Snapshot::new(&run, report.clone()).unwrap();
    for (check, expected) in run.assessment.checks.iter().zip(&report.references) {
        assert_eq!(view.current(check), Some(expected));
    }
    assert_eq!(view.current(&run.assessment.checks[2]), None);
    for field in [
        "target_id",
        "run_id",
        "trial_id",
        "attempt_id",
        "assessment_digest",
        "key",
    ] {
        let mut wrong = serde_json::to_value(&report).unwrap();
        wrong["references"][0][field] = serde_json::json!(Uuid::new_v4());
        assert!(Snapshot::new(&run, serde_json::from_value(wrong).unwrap()).is_none());
    }
    let mut stale = run.clone();
    stale.assessment.digest = "other".into();
    assert!(Snapshot::new(&stale, report).is_none());
}

#[test]
fn histories_cannot_replace_or_cross_the_displayed_trial() {
    let (_, report) = example();
    let latest = &report.references[0];
    let prior = JudgeReference {
        id: Uuid::new_v4(),
        ..latest.clone()
    };
    assert!(valid_history(latest, &[latest.clone(), prior.clone()]));
    assert!(!valid_history(latest, &[prior, latest.clone()]));
    assert!(!valid_history(latest, &report.references));
    assert!(!valid_history(latest, &vec![latest.clone(); 101]));
}

#[test]
fn new_decisions_require_an_explicit_verdict_and_nonempty_bounded_utf8_reason() {
    let (run, report) = example();
    let view = Snapshot::new(&run, report).unwrap();
    let check = &run.assessment.checks[2];
    let mut draft = editor::draft_for(&view, check).unwrap();
    assert_eq!(draft.previous_id, None);
    assert_eq!(draft.verdict, Verdict::NotRun);
    draft.reason = "é".repeat(512);
    assert!(editor::denial(&view, check, &draft).is_some());
    for verdict in [Verdict::Inconclusive, Verdict::Pass, Verdict::Fail] {
        draft.verdict = verdict;
        assert_eq!(editor::denial(&view, check, &draft), None);
    }
    for reason in ["   ".into(), "bad\0input".into(), "é".repeat(513)] {
        draft.reason = reason;
        assert!(editor::denial(&view, check, &draft).is_some());
    }
}

#[test]
fn refreshing_a_correction_never_silently_moves_it_to_another_reference() {
    let (run, mut report) = example();
    let view = Snapshot::new(&run, report.clone()).unwrap();
    let check = &run.assessment.checks[0];
    let mut draft = editor::draft_for(&view, check).unwrap();
    assert_eq!(draft.previous_id, Some(report.references[0].id));
    assert_eq!(draft.assessment_digest, run.assessment.digest);
    draft.verdict = Verdict::Fail;
    draft.reason = "The response omits the requested detail.".into();
    assert_eq!(editor::denial(&view, check, &draft), None);
    assert!(editor::denial(&view, &run.assessment.checks[1], &draft).is_some());
    report.references[0].id = Uuid::new_v4();
    let refreshed = Snapshot::new(&run, report).unwrap();
    assert!(editor::denial(&refreshed, check, &draft).is_some());
    draft.assessment_digest = "other".into();
    assert!(editor::denial(&view, check, &draft).is_some());
    let mut deterministic = check.clone();
    deterministic.provisional = false;
    assert!(editor::draft_for(&view, &deterministic).is_none());
}
