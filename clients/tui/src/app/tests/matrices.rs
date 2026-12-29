use super::*;
use crate::{state::Matrix, wire::LogScope};
use airstrike_model::{Cell, Definition, Job, Obligation, PlannedCheck, Run, Verdict};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn example() -> Definition {
    serde_json::from_value(json!({
        "dimensions":[{"key":"os","name":"OS","values":["Linux","BSD"]},{"key":"role","name":"Role","values":["Viewer","Editor"]}],
        "actions":[{"key":"save","name":"Save"}],
        "behaviors":[{"key":"response","action":"save","name":"Decision"},{"key":"bytes","action":"save","name":"Contents"}],
        "cases":[{"key":"save-document","name":"Save the document"}],
        "matrices":[{
            "key":"editing", "name":"Document editing", "dimensions":["os","role"],
            "columns":["behavior:response","behavior:bytes"],
            "variants":[
                {"config":{"os":"Linux","role":"Viewer"},"cells":{"behavior:response":"required","behavior:bytes":"required"}},
                {"config":{"os":"BSD","role":"Editor"},"cells":{"behavior:response":"off","behavior:bytes":"not_applicable"}}
            ]
        },{"key":"export","name":"Export"}]
    })).unwrap()
}

fn open(access: Access) -> App {
    let mut app = ready(access);
    app.work.store.detail.as_mut().unwrap().definition = example();
    press(&mut app, 'm');
    press(&mut app, '\n');
    app
}

fn past_run(app: &mut App) -> (Uuid, Uuid) {
    let target_id = app.work.queue.target().unwrap();
    let id = Uuid::new_v4();
    let job = Uuid::new_v4();
    let mut run = Run {
        id,
        target_id,
        ..Default::default()
    };
    run.plan.revision = 4;
    run.plan.definition = example();
    run.plan.definition.matrices[0].name = "Before rename".into();
    run.plan.definition.matrices[0].columns.reverse();
    let config = run.plan.definition.matrices[0].variants[0].config.clone();
    let mut assignment = Assignment {
        key: "work".into(),
        case: "save-document".into(),
        ..Default::default()
    };
    for (key, verdict) in [("response", Verdict::Pass), ("bytes", Verdict::Fail)] {
        run.plan.obligations.push(Obligation {
            key: key.into(),
            config: config.clone(),
            action: "save".into(),
            behavior: key.into(),
            ..Default::default()
        });
        assignment.checks.push(PlannedCheck {
            key: format!("check-{key}"),
            behavior: key.into(),
            obligation: key.into(),
            ..Default::default()
        });
        run.assessment.cells.push(Cell {
            obligation: key.into(),
            verdict,
            ..Default::default()
        });
    }
    run.jobs.push(Job {
        id: job,
        assignment_key: assignment.key.clone(),
        ..Default::default()
    });
    run.plan.assignments.push(assignment);
    app.work.store.put_run(Box::new(run));
    app.work.rebuild();
    (id, job)
}

#[test]
fn matrix_listing_shows_sibling_tables_and_keeps_named_rows_independent() {
    let mut app = open(Access::Viewer);
    assert_eq!(
        app.work.route.page,
        Page::Spec(Matrix::Working, "editing".into())
    );
    let text = render(&mut app, 100, 24);
    for label in [
        "OS", "Role", "Decision", "Contents", "Linux", "Viewer", "[☑]", "☐", "—",
    ] {
        assert!(text.contains(label), "{label}: {text}");
    }
    press(&mut app, '\x1b');
    assert_eq!(app.work.sheet.keys(), ["editing", "export"]);
    key(&mut app, KeyCode::Down);
    press(&mut app, '\n');
    assert!(render(&mut app, 65, 16).contains("No cells yet"));
    assert_eq!(
        app.work.route.page,
        Page::Spec(Matrix::Working, "export".into())
    );
}

#[test]
fn switching_to_execution_preserves_column_id_and_drills_into_the_exact_check_and_job_log() {
    let mut app = open(Access::Operator);
    let (run, job) = past_run(&mut app);
    app.work.route.position.search("Linux".into());
    app.work.rebuild();
    key(&mut app, KeyCode::Right);
    assert_eq!(
        app.work.route.position.column.as_deref(),
        Some("behavior:bytes")
    );
    press(&mut app, 'M');
    let text = render(&mut app, 104, 25);
    assert!(text.contains("Before rename") && text.contains("working r7") && text.contains("r4"));
    assert!(text.contains("[×]") && text.contains("Contents · Fail"));
    assert_eq!(app.work.sheet.rows.len(), 1);
    assert_eq!(app.work.route.page.run_id(), Some(run));
    press(&mut app, '\n');
    assert_eq!(app.work.route.page.run_id(), Some(run));
    let keys = app.work.sheet.keys();
    assert!(keys.contains(&"bytes") && !keys.contains(&"response"));
    assert!(keys.contains(&"case-save-document"));
    key(&mut app, KeyCode::Down);
    press(&mut app, 'l');
    let logs = Page::Logs(LogScope {
        run,
        job: Some(job),
        attempt: None,
    });
    assert_eq!(app.work.route.page, logs);
    press(&mut app, '\x1b');
    press(&mut app, '\x1b');
    assert!(render(&mut app, 68, 17).contains("[×]"));
    press(&mut app, 'l');
    assert_eq!(app.work.route.page, logs);
    press(&mut app, '\x1b');
    press(&mut app, 'w');
    assert_eq!(
        app.work.route.position.column.as_deref(),
        Some("behavior:bytes")
    );
    assert_eq!(app.work.route.position.filter, "Linux");
    assert!(render(&mut app, 80, 20).contains("Specification r7"));
}

fn definition_write(request: &Request) -> &airstrike_model::SaveDefinition {
    let Operation::Write(write) = &request.operation else {
        panic!("Expected a write")
    };
    let Change::Definition(body) = &write.change else {
        panic!("Expected the reviewed definition")
    };
    body
}

#[test]
fn a_tick_is_revision_bound_and_updates_only_after_acknowledgment() {
    use airstrike_model::{CellIntent, Origin};
    let mut app = open(Access::Operator);
    let before = example();
    press(&mut app, 'x');
    assert!(app.work.queue.busy());
    assert!(render(&mut app, 80, 18).contains("[☑]"));
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let body = definition_write(&request);
    assert_eq!(body.revision, 7);
    let mut expected = before;
    let m = &mut expected.matrices[0];
    m.origin = Some(Origin::Manual);
    m.variants[0]
        .cells
        .insert("behavior:response".into(), CellIntent::Off);
    assert_eq!(body.definition, expected);
    let mut detail = app.work.store.detail.as_ref().unwrap().clone();
    detail.target.revision = 8;
    detail.definition = expected;
    response(&mut app, request, Reply::Saved(detail));
    assert!(render(&mut app, 80, 18).contains("[☐]"));
}

#[test]
fn editing_cannot_redirect_after_column_removal_or_change_frozen_and_inapplicable_cells() {
    let mut app = open(Access::Operator);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down);
    press(&mut app, 'x');
    assert!(!app.work.queue.busy());
    assert!(app.work.notice.1.contains("inapplicable"));
    let detail = app.work.store.detail.as_mut().unwrap();
    detail.definition.matrices[0].columns.pop();
    app.work.rebuild();
    press(&mut app, 'x');
    assert!(!app.work.queue.busy());
    past_run(&mut app);
    press(&mut app, 'M');
    assert!(app.act(Command::Tick).is_err());
    assert!(app.act(Command::BulkTick).is_err());
    let mut reader = open(Access::Viewer);
    for shortcut in ['x', 'b'] {
        press(&mut reader, shortcut);
        assert!(reader.work.notice.1.contains("Operator"));
        assert!(reader.dialog.is_none() && !reader.work.queue.busy());
    }
}

#[test]
fn filtered_bulk_edits_preview_exact_changes_and_skip_inapplicable_cells() {
    use airstrike_model::CellIntent;
    let mut app = open(Access::Operator);
    app.work.route.position.search("BSD".into());
    app.work.rebuild();
    press(&mut app, 'b');
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 100, 25);
    assert!(!app.work.queue.busy());
    assert!(
        review.contains("1 cell will change") && review.contains("Skipped as inapplicable  1"),
        "{review}"
    );
    press(&mut app, 'y');
    let body = definition_write(app.work.queue.outgoing.back().unwrap());
    let variants = &body.definition.matrices[0].variants;
    assert_eq!(variants[0], example().matrices[0].variants[0]);
    assert_eq!(
        variants[1].cells["behavior:bytes"],
        CellIntent::NotApplicable
    );
    assert_eq!(variants[1].cells["behavior:response"], CellIntent::Required);
}

#[test]
fn a_refresh_cannot_change_the_requested_bulk_scope() {
    let mut app = open(Access::Operator);
    press(&mut app, 'b');
    app.work.store.detail.as_mut().unwrap().target.revision += 1;
    key(&mut app, KeyCode::F(2));
    assert!(!app.work.queue.busy());
    assert!(render(&mut app, 90, 22).contains("Revision changed"));
}
