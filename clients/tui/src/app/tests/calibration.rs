use super::*;
use airstrike_model::{
    Calibration, CalibrationGroup, CheckResult, Event, EventPage, Job, JudgeReference, Run, State,
    Verdict,
};

fn graded(app: &mut App) -> (Run, Calibration) {
    let mut run = Run {
        id: Uuid::new_v4(),
        target_id: app.work.queue.target().unwrap(),
        status: State::Finished,
        jobs: vec![Job {
            id: Uuid::new_v4(),
            assignment_key: "case-1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    run.assessment.digest = "assessment-1".into();
    for verdict in [Verdict::Pass, Verdict::Inconclusive] {
        run.assessment.checks.push(CheckResult {
            provisional: true,
            assignment_key: "case-1".into(),
            behavior: "promise".into(),
            key: "case-1/step/promise".into(),
            step: "reply".into(),
            trial_id: Uuid::new_v4(),
            attempt_id: Some(Uuid::new_v4()),
            verdict,
            ..Default::default()
        });
    }
    let check = &run.assessment.checks[0];
    let report = Calibration {
        target_id: run.target_id,
        run_id: run.id,
        assessment_digest: run.assessment.digest.clone(),
        groups: vec![CalibrationGroup {
            behavior: "promise".into(),
            eligible: 2,
            reviewed: 1,
            abstentions: 1,
            reference_fail: 1,
            false_accepts: 1,
            ..Default::default()
        }],
        references: vec![JudgeReference {
            id: Uuid::new_v4(),
            target_id: run.target_id,
            run_id: run.id,
            assessment_digest: run.assessment.digest.clone(),
            key: check.key.clone(),
            trial_id: check.trial_id,
            attempt_id: check.attempt_id.unwrap(),
            verdict: Verdict::Fail,
            reason: "Promised a refund".into(),
            ..Default::default()
        }],
    };
    app.work.store.put_run(Box::new(run.clone()));
    app.work.open(Page::Run(run.id));
    (run, report)
}

fn open_review(app: &mut App, report: &Calibration) {
    let count = app.work.queue.outgoing.len();
    press(app, 'K');
    assert_eq!(app.work.route.page, Page::Calibration(report.run_id));
    assert_eq!(app.work.queue.outgoing.len(), count + 1);
    let request = app.work.queue.outgoing.pop_back().unwrap();
    assert!(
        matches!(request.operation, Operation::Read(Fetch::Calibration(id)) if id == report.run_id)
    );
    response(app, request, Reply::Calibration(report.clone()));
}

#[test]
fn comparison_and_history_load_only_on_request_and_keep_trials_separate() {
    let mut app = ready(Access::Viewer);
    let (run, report) = graded(&mut app);
    assert!(!app.work.queue.outgoing.iter().any(|req| matches!(
        req.operation,
        Operation::Read(Fetch::Calibration(_) | Fetch::ReferenceHistory(_))
    )));
    press(&mut app, '\n');
    assert_eq!(app.work.route.page, Page::Job(run.id, run.jobs[0].id));
    open_review(&mut app, &report);
    assert!(render(&mut app, 100, 25).contains("1 of 2 reviewed"));
    let rows = &app.work.sheet.rows;
    assert_eq!(rows[0].status, "Human fail");
    assert!(rows[0].detail.contains("Promised a refund"));
    assert_eq!(rows[1].status, "Unreviewed");
    assert!(!rows[1].detail.contains("Promised a refund"));
    assert!(rows[2].detail.contains("False accepts  1 of 1"));
    press(&mut app, 'H');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Read(Fetch::ReferenceHistory(subject)) = &request.operation else {
        panic!()
    };
    assert_eq!(subject.trial, report.references[0].trial_id);
    let history = Reply::ReferenceHistory(subject.clone(), report.references.clone());
    response(&mut app, request, history);
    assert!(app.work.sheet.rows[0].detail.contains("Promised a refund"));
    app.work.store.append_events(EventPage {
        entries: vec![Event {
            sequence: 1,
            kind: "judge_reference.recorded".into(),
            run_id: Some(run.id),
            ..Default::default()
        }],
        ..Default::default()
    });
    assert!(app.work.store.reference_history.is_none());
    press(&mut app, '\u{1b}');
    assert!(app.work.store.calibration.is_none());
    assert!(
        matches!(app.work.queue.outgoing.back().unwrap().operation, Operation::Read(Fetch::Calibration(id)) if id == run.id)
    );
}

#[test]
fn deterministic_and_running_results_have_no_judge_review_actions() {
    let mut app = ready(Access::Operator);
    let (mut run, _) = graded(&mut app);
    for (status, provisional) in [(State::Running, true), (State::Finished, false)] {
        run.status = status;
        for check in &mut run.assessment.checks {
            check.provisional = provisional;
        }
        app.work.store.put_run(Box::new(run.clone()));
        for page in [Page::Run(run.id), Page::Job(run.id, run.jobs[0].id)] {
            app.work.open(page);
            assert!(!app.work.sheet.actions.iter().any(|a| a.key == 'K'));
        }
    }
}
