use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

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

fn click(ctx: &Context, app: &mut Session, run: &Run, label: &str) {
    let mut frame = |events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(report) = app.judge_review(ui, run) {
                    app.human_reference(ui, &report, &run.assessment.checks[0]);
                }
            },
        );
        out.textures_delta.clear();
        out
    };
    let pos = frame(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing button {label}"));
    for pressed in [true, false] {
        frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
}

async fn exchange(
    app: &mut Session,
    listener: &TcpListener,
    request: &str,
    post: Option<&ReferenceInput>,
    response: &impl serde::Serialize,
) {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        while !data.ends_with(b"\r\n\r\n") {
            data.push(socket.read_u8().await.unwrap());
        }
        let header = String::from_utf8(data).unwrap();
        assert_eq!(header.lines().next().unwrap(), format!("{request} HTTP/1.1"));
        if let Some(post) = post {
            let lower = header.to_ascii_lowercase();
            let size = lower.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap();
            let mut body = vec![0; size.parse().unwrap()];
            socket.read_exact(&mut body).await.unwrap();
            assert_eq!(serde_json::from_slice::<ReferenceInput>(&body).unwrap(), *post);
        }
        let body = serde_json::to_string(response).unwrap();
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
        socket.write_all(response.as_bytes()).await.unwrap();
        loop {
            if let Some(reply) = app.net.poll() {
                reply.result.unwrap()(app);
                return;
            }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn desktop_buttons_read_then_correct_one_reference_without_mutating_the_run() {
    let (run, mut report) = example();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let api = Client::new(&url, "test-only-token").unwrap();
    let ctx = Context::default();
    let mut app = Session::new(Network::new(&ctx, api), Theme::MaterialLight);
    let mut detail = TargetDetail::default();
    detail.target.id = run.target_id;
    detail.target.access = Access::Viewer;
    app.selected = Some(run.target_id);
    app.work.detail = Some(Arc::new(detail));
    app.work.execution.selected = Some(run.id);
    app.work.execution.run = Some(Arc::new(run.clone()));
    let path = format!(
        "/api/v1/targets/{}/runs/{}/calibration",
        run.target_id, run.id
    );
    let get = format!("GET {path}");
    click(&ctx, &mut app, &run, "Review Judge decisions");
    exchange(&mut app, &listener, &get, None, &report).await;
    let prior = report.references[0].clone();
    click(&ctx, &mut app, &run, "Reference history");
    let history = format!(
        "{get}/history?key={}&trial_id={}",
        prior.key, prior.trial_id
    );
    exchange(&mut app, &listener, &history, None, &[&prior]).await;
    assert_eq!(app.work.review.human.history, std::slice::from_ref(&prior));
    for (access, archived, stale) in [
        (Access::Viewer, false, false),
        (Access::Owner, true, false),
        (Access::Operator, false, true),
        (Access::Operator, false, false),
    ] {
        let target = &mut Arc::make_mut(app.work.detail.as_mut().unwrap()).target;
        target.access = access;
        target.archived = archived;
        app.stale = stale;
        click(&ctx, &mut app, &run, "Correct reference");
        assert_eq!(
            app.work.review.human.draft.is_some(),
            access == Access::Operator && !stale
        );
        assert!(app.net.write_key().is_none());
    }
    click(&ctx, &mut app, &run, "fail");
    let draft = app.work.review.human.draft.as_mut().unwrap();
    draft.reason = "Missing detail".into();
    let expected = draft.clone();
    assert_eq!(expected.verdict, Verdict::Fail);
    assert_eq!(expected.previous_id, Some(prior.id));
    assert!(app.net.write_key().is_none());
    click(&ctx, &mut app, &run, "Save correction");
    let next = JudgeReference {
        id: Uuid::new_v4(),
        previous_id: Some(prior.id),
        reason: expected.reason.clone(),
        verdict: Verdict::Fail,
        ..prior
    };
    exchange(
        &mut app,
        &listener,
        &format!("POST {path}"),
        Some(&expected),
        &next,
    )
    .await;
    report.references[0] = next.clone();
    exchange(&mut app, &listener, &get, None, &report).await;
    let state = &app.work.review.human;
    assert_eq!(
        state
            .snapshot
            .as_ref()
            .unwrap()
            .current(&run.assessment.checks[0]),
        Some(&next)
    );
    assert!(state.draft.is_none() && !state.refresh_needed && state.history.is_empty());
    assert_eq!(app.work.execution.run.as_deref(), Some(&run));
}
