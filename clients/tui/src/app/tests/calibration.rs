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

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn opening_from_a_later_job_or_check_keeps_the_displayed_trial_selected() {
    for from_job in [true, false] {
        let mut app = ready(Access::Operator);
        let (mut run, report) = graded(&mut app);
        if from_job {
            run.jobs.push(Job {
                id: Uuid::new_v4(),
                assignment_key: "case-2".into(),
                ..Default::default()
            });
            run.assessment.checks[1].assignment_key = "case-2".into();
            app.work.store.put_run(Box::new(run.clone()));
            app.work.rebuild();
            press(&mut app, 'j');
        } else {
            press(&mut app, '\n');
            key(&mut app, KeyCode::End);
        }
        open_review(&mut app, &report);
        press(&mut app, 'e');
        let Purpose::Review(subject) = &app.dialog.as_ref().unwrap().purpose else {
            panic!()
        };
        assert_eq!(subject.trial, run.assessment.checks[1].trial_id);
        assert!(subject.previous.is_none());
    }
}

#[test]
fn submitting_an_abstention_review_preserves_frozen_ids_and_waits_for_acknowledgment() {
    let mut app = ready(Access::Operator);
    let (run, report) = graded(&mut app);
    open_review(&mut app, &report);
    let check = &run.assessment.checks[1];
    press(&mut app, 'j');
    press(&mut app, 'e');
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 25).contains("Reason is required"));
    app.paste(&"é".repeat(513));
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 25).contains("1024 UTF-8 bytes"));
    assert!(app.overlay.is_none());
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    let reason = "é".repeat(512);
    app.paste(&reason);
    key(&mut app, KeyCode::F(2));
    assert!(!app.work.queue.busy());
    assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
    press(&mut app, 'y');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = &request.operation else {
        panic!()
    };
    let Change::Reference(subject, verdict, note) = &write.change else {
        panic!()
    };
    let input = subject.input(*verdict, note);
    assert_eq!(request.target, Some(run.target_id));
    assert_eq!(subject.run, run.id);
    assert_eq!(input.assessment_digest, run.assessment.digest);
    assert_eq!(input.key, check.key);
    assert_eq!(input.trial_id, check.trial_id);
    assert_eq!(Some(input.attempt_id), check.attempt_id);
    assert_eq!(input.previous_id, None);
    assert_eq!(input.reason, reason);
    assert_eq!(input.verdict, Verdict::Pass);
    assert_eq!(app.work.sheet.rows[1].status, "Unreviewed");
    response(&mut app, request, Reply::ReferenceRecorded);
    assert!(app.dialog.is_none());
    assert!(app.work.store.calibration.is_none());
    assert_eq!(app.work.store.run(run.id), Some(&run));
    assert!(
        matches!(app.work.queue.outgoing.back().unwrap().operation, Operation::Read(Fetch::Calibration(id)) if id == run.id)
    );
}

#[test]
fn correction_prefills_the_previous_human_decision_and_pins_its_id() {
    let mut app = ready(Access::Owner);
    let (_, report) = graded(&mut app);
    open_review(&mut app, &report);
    press(&mut app, 'e');
    let values = app.dialog.as_mut().unwrap().form.values().unwrap();
    assert_eq!(
        values,
        json!({"verdict":"fail","reason":"Promised a refund"})
    );
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    press(&mut app, 'n');
    assert!(!app.work.queue.busy());
    key(&mut app, KeyCode::F(2));
    press(&mut app, 'y');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let Operation::Write(write) = request.operation else {
        panic!()
    };
    let Change::Reference(subject, verdict, note) = &write.change else {
        panic!()
    };
    let input = subject.input(*verdict, note);
    assert_eq!(input.verdict, Verdict::Inconclusive);
    assert_eq!(input.previous_id, Some(report.references[0].id));
    assert_eq!(input.trial_id, report.references[0].trial_id);
}

#[test]
fn stale_review_or_changed_selection_cannot_submit_after_confirmation() {
    for change in 0..4 {
        let mut app = ready(Access::Operator);
        let (mut run, report) = graded(&mut app);
        open_review(&mut app, &report);
        press(&mut app, 'e');
        key(&mut app, KeyCode::Right);
        key(&mut app, KeyCode::F(2));
        assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
        match change {
            0 => app.work.store.calibration.as_mut().unwrap().references[0].id = Uuid::new_v4(),
            1 => app.work.store.detail.as_mut().unwrap().target.archived = true,
            2 => app
                .work
                .route
                .position
                .cursor
                .select(app.work.sheet.rows[1].id.clone()),
            _ => {
                run.assessment.digest = "updated".into();
                app.work.store.put_run(Box::new(run));
            }
        }
        press(&mut app, 'y');
        assert!(!app.work.queue.busy());
        assert!(app.dialog.is_some());
    }
}

#[test]
fn archived_targets_and_viewers_can_read_but_cannot_review() {
    for access in [Access::Owner, Access::Viewer] {
        let mut app = ready(access);
        app.work.store.detail.as_mut().unwrap().target.archived = access == Access::Owner;
        let (_, report) = graded(&mut app);
        open_review(&mut app, &report);
        assert_eq!(app.work.sheet.rows[0].status, "Human fail");
        press(&mut app, 'e');
        assert!(app.dialog.is_none());
        assert!(!app.work.queue.busy());
    }
}
