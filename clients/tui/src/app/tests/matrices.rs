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
fn products_page_and_keep_cell_identity_across_chat_ticks_and_bulk_scopes() {
    use airstrike_model::ProductIntent;
    let mut app = ready(Access::Operator);
    let mut def = example();
    def.dimensions[0].values = (0..40).map(|i| format!("OS-{i:02}")).collect();
    let m = &mut def.matrices[0];
    m.variants.clear();
    m.product = Some(
        serde_json::from_value(json!({
            "default":"off","overrides":[
              {"config":{"os":"OS-32","role":"Viewer"},"cells":{
                "behavior:response":{"expected":{"text":"Deny save"}},
                "behavior:bytes":{"intent":"not_applicable"}
              }}
            ]
        }))
        .unwrap(),
    );
    app.work.store.detail.as_mut().unwrap().definition = def;
    press(&mut app, 'm');
    press(&mut app, '\n');
    assert_eq!(app.work.sheet.rows.len(), 64);
    press(&mut app, ']');
    assert_eq!(app.work.sheet.rows.len(), 16);
    let view = app.chat_view().unwrap();
    assert_eq!(view.config["os"], "OS-32");
    assert!(app.work.sheet.rows[0].detail.contains("Deny save"));
    app.work.route.position.search("OS-32 Viewer".into());
    app.work.rebuild();
    assert_eq!(app.work.sheet.rows.len(), 1);
    press(&mut app, 'b');
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 25).contains("1 cell will change"));
    press(&mut app, 'y');
    let request = app.work.queue.outgoing.pop_back().unwrap();
    let body = definition_write(&request);
    let matrix = &body.definition.matrices[0];
    let product = matrix.product.as_ref().unwrap();
    let (intent, expected) = product.cell(&view.config, "behavior:response");
    assert_eq!(intent, ProductIntent::Required);
    assert_eq!(expected.unwrap().text, "Deny save");
    assert_eq!(matrix.totals(&body.definition).unwrap().required, 1);
    assert!(matrix.variants.is_empty());
    let mut detail = app.work.store.detail.as_ref().unwrap().clone();
    detail.target.revision += 1;
    detail.definition = body.definition.clone();
    response(&mut app, request, Reply::Saved(detail));
    press(&mut app, 'b');
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 25).contains("79 cells will change"));
    press(&mut app, 'y');
    let body = definition_write(app.work.queue.outgoing.back().unwrap());
    let matrix = &body.definition.matrices[0];
    assert_eq!(matrix.product.as_ref().unwrap().overrides.len(), 1);
    assert_eq!(matrix.totals(&body.definition).unwrap().required, 80);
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

fn replace(app: &mut App, text: &str) {
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    app.paste(text);
}

#[test]
fn first_matrix_previews_its_scope_and_uses_only_chosen_dimension_values() {
    let mut app = ready(Access::Operator);
    let mut def = example();
    def.matrices.clear();
    app.work.store.detail.as_mut().unwrap().definition = def.clone();
    press(&mut app, 'm');
    press(&mut app, 'a');
    for value in [
        "save-flow",
        "Save flow",
        "Check the response",
        "os, role",
        "action:save",
    ] {
        app.paste(value);
        key(&mut app, KeyCode::Tab);
    }
    replace(&mut app, r#"{"role":["Viewer"]}"#);
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 110, 25);
    assert!(
        review.contains("first matrix limits") && review.contains("+2"),
        "{review}"
    );
    assert!(!app.work.queue.busy());
    press(&mut app, 'y');
    let saved = definition_write(app.work.queue.outgoing.back().unwrap());
    let m = &saved.definition.matrices[0];
    assert_eq!(m.key, "save-flow");
    assert_eq!(m.columns, ["action:save"]);
    assert_eq!(m.dimensions, ["os", "role"]);
    assert!(m.variants.is_empty());
    let totals = m.totals(&saved.definition).unwrap();
    assert_eq!((totals.rows, totals.undecided), (2, 2));
    assert_eq!(m.values["role"], ["Viewer"]);
    assert_eq!(saved.definition.cases, def.cases);
}

#[test]
fn generation_ticks_only_new_variants_without_replacing_decisions_or_cases() {
    use airstrike_model::{CellIntent, Origin};
    let mut app = open(Access::Operator);
    press(&mut app, 'G');
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 100, 25);
    assert!(
        review.contains("Required  2 → 6") && review.contains("Decisions removed  0"),
        "{review}"
    );
    press(&mut app, 'y');
    let saved = &definition_write(app.work.queue.outgoing.back().unwrap()).definition;
    let m = &saved.matrices[0];
    assert_eq!(m.origin, Some(Origin::Manual));
    assert!(m.variants.is_empty());
    assert_eq!(m.totals(saved).unwrap().required, 6);
    for original in &example().matrices[0].variants {
        assert_eq!(*m.saved_row(saved, &original.config).unwrap().1, *original);
    }
    let row = m
        .saved_row(
            saved,
            &serde_json::from_value(json!({"role":"Editor","os":"Linux"})).unwrap(),
        )
        .unwrap()
        .1;
    assert_eq!(row.cells["behavior:bytes"], CellIntent::Required);
    assert_eq!(saved.matrices[1], example().matrices[1]);
    assert_eq!(saved.cases, example().cases);
}

#[test]
fn reviewing_a_product_subset_counts_removed_rows_and_retains_matching_expectations() {
    let mut app = ready(Access::Operator);
    let mut def = example();
    let matrix = &mut def.matrices[0];
    matrix.variants.clear();
    matrix.values.insert("os".into(), vec!["Linux".into()]);
    matrix.product = Some(serde_json::from_value(json!({
        "default":"required","overrides":[
          {"config":{"os":"Linux","role":"Viewer"},"cells":{"behavior:response":{"expected":{"text":"Viewer decision"}}}},
          {"config":{"os":"Linux","role":"Editor"},"cells":{"behavior:bytes":{"intent":"off"}}}
        ]
    })).unwrap());
    app.work.store.detail.as_mut().unwrap().definition = def;
    press(&mut app, 'm');
    press(&mut app, 'e');
    for _ in 0..4 {
        key(&mut app, KeyCode::Tab);
    }
    replace(&mut app, r#"{"role":["Viewer"]}"#);
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 100, 25);
    assert!(
        review.contains("+1 / −1") && review.contains("Decisions removed  1"),
        "{review}"
    );
    press(&mut app, 'y');
    let body = definition_write(app.work.queue.outgoing.back().unwrap());
    let matrix = &body.definition.matrices[0];
    assert!(matrix.variants.is_empty());
    let overrides = &matrix.product.as_ref().unwrap().overrides;
    assert_eq!(overrides.len(), 1);
    assert_eq!(
        overrides.values().next().unwrap()["behavior:response"]
            .expected
            .as_ref()
            .unwrap()
            .text,
        "Viewer decision"
    );
    assert_eq!(matrix.totals(&body.definition).unwrap().required, 4);
}

#[test]
fn layout_edits_preserve_identity_and_preview_dropped_decisions() {
    let mut app = open(Access::Operator);
    press(&mut app, 'g');
    press(&mut app, 'e');
    replace(&mut app, "Changed name");
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    replace(&mut app, "role, os");
    key(&mut app, KeyCode::Tab);
    replace(&mut app, "behavior:bytes");
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 100, 25);
    assert!(review.contains("Decisions removed  2"), "{review}");
    press(&mut app, 'y');
    let saved = &definition_write(app.work.queue.outgoing.back().unwrap()).definition;
    let mut expected = example();
    let m = &mut expected.matrices[0];
    m.name = "Changed name".into();
    m.origin = Some(airstrike_model::Origin::Manual);
    m.dimensions.reverse();
    m.columns.remove(0);
    for v in &mut m.variants {
        v.cells.remove("behavior:response");
    }
    assert_eq!(saved, &expected);
}

fn profiled() -> App {
    let mut app = open(Access::Operator);
    let matrix = &mut app.work.store.detail.as_mut().unwrap().definition.matrices[0];
    matrix.variants.truncate(1);
    matrix.values.insert("os".into(), vec!["Linux".into()]);
    matrix.profiles = serde_json::from_value(json!([
        {"name":"Desktop", "when":{"os":["Linux"],"role":["Viewer"]}},
        {"name":"Service", "when":{"os":["BSD"],"role":["Editor"]}}
    ]))
    .unwrap();
    app.work.rebuild();
    app
}

#[test]
fn editing_subsets_generates_supported_unticked_rows_and_keeps_profiles() {
    use airstrike_model::CellIntent;
    let mut app = profiled();
    let before = app.work.store.detail.as_ref().unwrap().definition.matrices[0].clone();
    press(&mut app, 'g');
    press(&mut app, 'e');
    for _ in 0..4 {
        key(&mut app, KeyCode::Tab);
    }
    replace(&mut app, "{}");
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 100, 25);
    assert!(
        review.contains("+1") && review.contains("Required  2 → 2"),
        "{review}"
    );
    press(&mut app, 'y');
    let matrix = &definition_write(app.work.queue.outgoing.back().unwrap())
        .definition
        .matrices[0];
    assert_eq!(matrix.profiles, before.profiles);
    assert_eq!(matrix.variants[0], before.variants[0]);
    assert!(matrix.values.is_empty());
    assert_eq!(matrix.variants.len(), 2);
    let new = &matrix.variants[1];
    assert_eq!(new.config["os"], "BSD");
    assert_eq!(new.config["role"], "Editor");
    assert_eq!(new.cells.len(), 2);
    assert!(new.cells.values().all(|&intent| intent == CellIntent::Off));
}

#[test]
fn manual_rows_and_layout_edits_cannot_bypass_profiles() {
    let mut app = profiled();
    press(&mut app, 'a');
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 20).contains("No matrix profile"));
    assert!(!app.work.queue.busy());

    let mut app = profiled();
    press(&mut app, 'g');
    press(&mut app, 'e');
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    replace(&mut app, "os");
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 20).contains("Keep the parameter role"));
    assert!(!app.work.queue.busy());
}

#[test]
fn frozen_read_only_and_stale_drafts_cannot_generate_or_edit_matrices() {
    let mut app = open(Access::Viewer);
    for key in ['G', 'e', 'g', 'a'] {
        press(&mut app, key);
        assert!(app.dialog.is_none());
    }
    let mut app = open(Access::Owner);
    past_run(&mut app);
    press(&mut app, 'M');
    press(&mut app, 'G');
    assert!(app.dialog.is_none());
    press(&mut app, 'w');
    press(&mut app, 'G');
    app.work.store.detail.as_mut().unwrap().target.revision += 1;
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 20).contains("Revision changed"));
    assert!(!app.work.queue.busy());
}

#[test]
fn retiring_a_table_leaves_its_siblings_and_cases_unchanged() {
    let mut app = open(Access::Operator);
    press(&mut app, 'g');
    press(&mut app, 'D');
    assert!(!app.work.queue.busy());
    assert!(render(&mut app, 92, 20).contains("Test cases keep their current settings"));
    press(&mut app, 'y');
    let mut expected = example();
    expected.matrices.remove(0);
    assert_eq!(
        definition_write(app.work.queue.outgoing.back().unwrap()).definition,
        expected
    );
}

#[test]
fn final_matrix_retirement_requires_explicit_case_deactivation_in_the_same_revision() {
    let mut app = open(Access::Operator);
    app.work
        .store
        .detail
        .as_mut()
        .unwrap()
        .definition
        .matrices
        .pop();
    press(&mut app, 'g');
    press(&mut app, 'D');
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 95, 20).contains("Choose to disable"));
    assert!(!app.work.queue.busy() && app.overlay.is_none());
    press(&mut app, ' ');
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 95, 20).contains("Also disable 1 test case"));
    press(&mut app, 'y');
    let write = definition_write(app.work.queue.outgoing.back().unwrap());
    assert_eq!(write.revision, 7);
    assert!(write.definition.matrices.is_empty());
    assert_eq!(write.definition.cases.len(), 1);
    assert!(write.definition.cases[0].disabled);
}

fn add_coordinator(app: &mut App) {
    use airstrike_model::{Agent, AgentRole, Origin};
    let def = &mut app.work.store.detail.as_mut().unwrap().definition;
    def.matrices[0].origin = Some(Origin::Inferred);
    def.agents.push(Agent {
        key: "lead".into(),
        role: AgentRole::Coordinator,
        ..Default::default()
    });
    app.work.rebuild();
}

#[test]
fn cell_questions_pin_the_frozen_run_variant_and_column_without_sending() {
    let mut app = open(Access::Operator);
    add_coordinator(&mut app);
    let (run, _) = past_run(&mut app);
    key(&mut app, KeyCode::Right);
    press(&mut app, 'M');
    press(&mut app, 'C');
    let dialog = app.dialog.as_mut().unwrap();
    assert!(
        matches!(&dialog.purpose, Purpose::Chat(agent, view) if agent == "lead" && view.run_id == Some(run) && view.revision == 7 && view.column == "behavior:bytes")
    );
    let message = dialog.form.values().unwrap();
    for term in [
        "editing",
        &run.to_string(),
        "r4",
        "os=Linux",
        "role=Viewer",
        "behavior:bytes",
        "Fail",
    ] {
        assert!(
            message.as_str().unwrap().contains(term),
            "{term} in {message}"
        );
    }
    assert!(!app.work.queue.busy());
}

#[test]
fn only_an_owner_can_draft_approval_for_an_inferred_matrix() {
    let mut app = open(Access::Operator);
    add_coordinator(&mut app);
    press(&mut app, 'g');
    press(&mut app, 'U');
    assert!(app.dialog.is_none() && app.work.notice.1.contains("Owner"));
    app.work.store.detail.as_mut().unwrap().target.access = Access::Owner;
    app.work.rebuild();
    press(&mut app, 'U');
    assert_eq!(
        app.dialog.as_mut().unwrap().form.values().unwrap(),
        "/approve matrix editing @7"
    );
    assert!(!app.work.queue.busy());
}

#[test]
fn adding_one_variant_keeps_the_table_domains_and_rejects_duplicates() {
    let mut app = open(Access::Operator);
    let original = example();
    press(&mut app, 'a');
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 88, 18).contains("already exists"));
    assert!(!app.work.queue.busy());
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    let review = render(&mut app, 92, 20);
    assert!(
        review.contains("os=BSD") && review.contains("role=Viewer"),
        "{review}"
    );
    press(&mut app, 'y');
    let saved = &definition_write(app.work.queue.outgoing.back().unwrap()).definition;
    let m = &saved.matrices[0];
    assert!(m.values.is_empty());
    assert_eq!(m.variants[..2], original.matrices[0].variants);
    assert_eq!(m.variants.len(), 3);
    assert!(m.variants[2].cells.is_empty());
    assert_eq!(m.variants[2].config["os"], "BSD");
    assert_eq!(m.variants[2].config["role"], "Viewer");
}

#[test]
fn manual_variant_entry_obeys_subsets_and_shared_invalid_combinations() {
    let mut app = open(Access::Operator);
    let def = &mut app.work.store.detail.as_mut().unwrap().definition;
    def.matrices[0].variants.clear();
    def.matrices[0]
        .values
        .insert("os".into(), vec!["BSD".into()]);
    def.exclusions.push(
        serde_json::from_value(json!({
            "key": "no-viewer", "when":{"role":["Viewer"]}, "invalid":true
        }))
        .unwrap(),
    );
    app.work.rebuild();
    press(&mut app, 'a');
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    assert!(render(&mut app, 100, 20).contains("invalid-combination"));
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    press(&mut app, 'y');
    let m = &definition_write(app.work.queue.outgoing.back().unwrap())
        .definition
        .matrices[0];
    assert_eq!(m.values["os"], ["BSD"]);
    assert_eq!(m.variants.len(), 1);
    assert_eq!(m.variants[0].config["os"], "BSD");
    assert_eq!(m.variants[0].config["role"], "Editor");
}

#[test]
fn explicit_cell_state_edit_can_reopen_an_inapplicable_cell_as_undecided() {
    let mut app = open(Access::Operator);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Down);
    press(&mut app, 'v');
    assert!(render(&mut app, 92, 20).contains("Not applicable"));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::F(2));
    let body = definition_write(app.work.queue.outgoing.back().unwrap());
    let mut expected = example();
    let m = &mut expected.matrices[0];
    m.origin = Some(airstrike_model::Origin::Manual);
    m.variants[1].cells.remove("behavior:bytes");
    assert_eq!(body.definition, expected);
}

#[test]
fn chat_uses_semantic_column_and_complete_variant_even_after_filtering() {
    let mut app = open(Access::Owner);
    app.work.route.position.search("BSD".into());
    app.work.rebuild();
    let view = app.chat_view().unwrap();
    assert_eq!(view.page, "matrix");
    assert_eq!(view.kind, "cell");
    assert_eq!(view.key, "editing");
    assert_eq!(view.column, "behavior:response");
    assert_eq!(view.from, Some(airstrike_model::CellIntent::Off));
    assert_eq!(view.config, example().matrices[0].variants[1].config);
    assert_eq!(view.enabled, None);
    assert!(!view.dirty);
    key(&mut app, KeyCode::Right);
    assert_eq!(
        app.chat_view().unwrap().from,
        Some(airstrike_model::CellIntent::NotApplicable)
    );
    app.work.route.position.column = Some("action:missing".into());
    let view = app.chat_view().unwrap();
    assert_eq!(view.kind, "matrix");
    assert!(view.column.is_empty() && view.config.is_empty());
    app.work.open(Page::Matrix(Matrix::Preview));
    assert!(app.chat_view().unwrap().dirty);
}

#[test]
fn chat_composer_docks_beside_the_matrix_and_can_show_the_full_selection() {
    let mut app = open(Access::Owner);
    add_coordinator(&mut app);
    key(&mut app, KeyCode::Right);
    press(&mut app, 'c');
    press(&mut app, 'a');
    app.paste("Explain");
    let screen = render(&mut app, 140, 32);
    for word in [
        "Chat · lead",
        "Decision",
        "Contents",
        "r7 · cell editing",
        "behavior:bytes",
        "role=Viewer",
        "Explain",
        "F4",
    ] {
        assert!(screen.contains(word), "{word} in {screen}");
    }
    for (width, height) in [(32, 10), (55, 14), (80, 24), (140, 32)] {
        let screen = render(&mut app, width, height);
        assert!(screen.contains("Explain") && screen.contains("F4"));
        key(&mut app, KeyCode::F(4));
        let Some(Overlay::Reader { text, .. }) = &app.overlay else {
            panic!()
        };
        for word in ["r7", "behavior:bytes", "os=Linux", "role=Viewer"] {
            assert!(text.contains(word));
        }
        press(&mut app, '\x1b');
        assert_eq!(
            app.dialog.as_mut().unwrap().form.values(),
            Some(json!("Explain"))
        );
    }
}

fn matrix_prompt(app: &mut App, prompt: &str) {
    press(app, 'c');
    press(app, 'a');
    app.paste(prompt);
    key(app, KeyCode::F(2));
    assert!(!app.work.queue.busy());
}

#[test]
fn direct_request_previews_the_exact_cell_and_sends_only_after_confirmation() {
    use airstrike_model::{CellIntent, Message};
    let mut app = open(Access::Owner);
    add_coordinator(&mut app);
    key(&mut app, KeyCode::Down);
    let cell = app.chat_view().unwrap();
    let request = "Turn on this button in this matrix";
    matrix_prompt(&mut app, request);
    let screen = render(&mut app, 94, 25);
    for word in [
        "Tick this cell",
        "behavior:response",
        "os=BSD",
        "role=Editor",
        "lead",
        "r7",
    ] {
        assert!(screen.contains(word), "{word} in {screen}");
    }
    press(&mut app, 'n');
    assert!(app.dialog.is_some() && !app.work.queue.busy());
    key(&mut app, KeyCode::F(2));
    press(&mut app, 'y');
    let Operation::Write(write) = &app.work.queue.outgoing.back().unwrap().operation else {
        panic!()
    };
    let Change::Message(body) = &write.change else {
        panic!()
    };
    assert_eq!(body.action, Some(airstrike_model::ChatAction::Enable));
    assert_eq!(body.content, request);
    assert_eq!(body.agent, "lead");
    assert_eq!(body.view.as_ref(), Some(&cell));
    assert_eq!(app.chat_view().unwrap(), cell);

    // A receipt closes the editor. Only the fresh Target snapshot changes a tick.
    let sent = app.work.queue.outgoing.pop_back().unwrap();
    response(
        &mut app,
        sent,
        Reply::Sent(Message {
            id: Uuid::new_v4(),
            target_id: cell.target_id,
            agent: "lead".into(),
            content: "Ticked the selected cell.".into(),
            ..Default::default()
        }),
    );
    assert!(app.dialog.is_none() && app.work.chat.visible && app.work.chat.focused);
    assert_eq!(app.chat_view().unwrap(), cell);
    let refresh = app.work.queue.outgoing.pop_front().unwrap();
    assert!(matches!(
        refresh.operation,
        Operation::Read(Fetch::Summary { .. })
    ));
    let mut detail = app.work.store.detail.clone().unwrap();
    detail.target.revision += 1;
    let variants = &mut detail.definition.matrices[0].variants;
    variants[1]
        .cells
        .insert(cell.column.clone(), CellIntent::Required);
    variants.reverse();
    response(
        &mut app,
        refresh,
        Reply::Summary(Snapshot {
            detail,
            ..Default::default()
        }),
    );
    let updated = app.chat_view().unwrap();
    assert_eq!(updated.revision, 8);
    assert_eq!(updated.config, cell.config);
    assert_eq!(updated.column, cell.column);
    assert_eq!(updated.from, Some(CellIntent::Required));
    let screen = render(&mut app, 164, 33);
    assert!(screen.contains("[☑]") && screen.contains("Chat · lead"));
}

#[test]
fn row_requires_an_explicit_noun_and_refresh_invalidates_approval() {
    let mut app = open(Access::Owner);
    add_coordinator(&mut app);
    matrix_prompt(&mut app, "/edit untick this row");
    let Some(Overlay::Confirm {
        text,
        approval: Approval::Submit(change),
        ..
    }) = &app.overlay
    else {
        panic!()
    };
    assert!(text.contains("Untick 2 cells"));
    let Change::Message(body) = change.as_ref() else {
        panic!()
    };
    let view = body.view.as_ref().unwrap();
    assert_eq!(view.kind, "row");
    assert_eq!(view.config, example().matrices[0].variants[0].config);
    assert!(view.column.is_empty() && view.from.is_none() && view.enabled.is_none());
    app.work.store.detail.as_mut().unwrap().target.revision += 1;
    press(&mut app, 'y');
    assert!(app.work.notice.1.contains("Target changed"));
    assert!(!app.work.queue.busy());
}

#[test]
fn protected_wrong_kind_and_frozen_selections_never_send_an_action() {
    let mut app = open(Access::Owner);
    add_coordinator(&mut app);
    let view = app.chat_view().unwrap();
    assert!(app.chat_request("lead", "Enable this host", &view).is_err());
    assert!(app.chat_request("other", "Enable this", &view).is_err());
    let mut preview = view.clone();
    preview.dirty = true;
    assert!(app.chat_request("lead", "Enable this", &preview).is_err());
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Right);
    assert!(
        app.chat_request("lead", "Turn on this cell", &app.chat_view().unwrap())
            .is_err()
    );
    let (run, _) = past_run(&mut app);
    press(&mut app, 'M');
    assert_eq!(app.chat_view().unwrap().run_id, Some(run));
    matrix_prompt(&mut app, "Turn off this button");
    assert!(app.overlay.is_none() && app.dialog.is_some());
    assert!(render(&mut app, 135, 30).contains("read-only"));
}
