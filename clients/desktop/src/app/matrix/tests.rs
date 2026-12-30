use super::*;
use crate::app::testing::{click, exchange};
use serde_json::json;
use tokio::net::TcpListener;

fn fixture(ctx: &Context, url: &str, access: Access) -> (Session, TargetDetail) {
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut app = Session::new(
        Network::new(ctx, Client::new(url, "test-only-token").unwrap()),
        Theme::MaterialLight,
    );
    let current: TargetDetail = serde_json::from_value(json!({
        "target":{"id":Uuid::new_v4(),"revision":7,"access":access},
        "definition":{
            "dimensions":[
                {"key":"format","name":"Format","values":["pdf","csv"]},
                {"key":"os","name":"Platform","values":["linux","windows"]}
            ],
            "actions":[{"key":"open","name":"Open document"}],
            "behaviors":[{"key":"public","name":"Share link","action":"publish"}],
            "cases":[{"key":"basic"}],
            "matrices":[
                {"key":"basic","name":"Lifecycle","dimensions":["os","format"],
                 "columns":["action:open","behavior:public"],
                 "variants":[
                    {"config":{"format":"csv","os":"linux"},"cells":{"action:open":"required","behavior:public":"not_applicable"}},
                    {"config":{"format":"pdf","os":"windows"},"cells":{"action:open":"off"}},
                    {"config":{"format":"pdf","os":"linux"},"cells":{"action:open":"off"}}
                 ]},
                {"key":"other","name":"Sharing"}
            ]
        }
    })).unwrap();
    app.selected = Some(current.target.id);
    app.work.page = Page::Matrix;
    app.work.detail = Some(Arc::new(current.clone()));
    (app, current)
}

fn screen(ctx: &Context, app: &mut Session, current: &TargetDetail) -> Vec<String> {
    let mut output = ctx.run_ui(Default::default(), |ui| app.matrix(ui, current));
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn product_paging_and_filtered_ticks_apply_only_to_the_selected_coordinate() {
    let ctx = Context::default();
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:1", Access::Operator);
    current.definition.dimensions[0].values = (0..40).map(|i| format!("type{i:02}")).collect();
    let m = &mut current.definition.matrices[0];
    m.variants.clear();
    m.product = Some(serde_json::from_value(json!({"default":"off"})).unwrap());
    app.work.detail = Some(Arc::new(current.clone()));
    let text = screen(&ctx, &mut app, &current);
    assert!(text.iter().any(|s| s == "80 configurations"));
    click(&ctx, "Next rows", |ui| app.matrix(ui, &current));
    let text = screen(&ctx, &mut app, &current);
    assert!(text.iter().any(|s| s == "Rows 65–80 of 80"));
    app.work.matrix.board.filter = "type39 Windows".into();
    click(&ctx, "Tick matches", |ui| app.matrix(ui, &current));
    let board = &mut app.work.matrix.board;
    let body = board.draft.as_ref().unwrap().save(&current).unwrap();
    let matrix = &body.definition.matrices[0];
    assert!(matrix.variants.is_empty());
    let product = matrix.product.as_ref().unwrap();
    assert_eq!(product.overrides.len(), 1);
    let (config, decisions) = product.overrides.first_key_value().unwrap();
    assert_eq!(config["format"], "type39");
    assert_eq!(config["os"], "windows");
    assert_eq!(decisions.len(), 2);
    board.selected = Some((config.clone(), "action:open".into()));
    let mut view = ChatView::default();
    app.work.matrix.describe(&mut view, &body.definition, None);
    assert_eq!(view.config, *config);
    assert_eq!(view.from, Some(CellIntent::Required));
}

#[tokio::test]
async fn filtered_ticks_submit_only_the_reviewed_matrix_revision() {
    let ctx = Context::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (mut app, current) = fixture(&ctx, &url, Access::Operator);
    let text = screen(&ctx, &mut app, &current);
    for name in [
        "Lifecycle",
        "Platform",
        "Format",
        "Open document",
        "Share link",
    ] {
        assert!(text.iter().any(|s| s == name), "{name} absent in {text:?}");
    }
    app.work.matrix.board.filter = "PDF Linux".into();
    click(&ctx, "Tick matches", |ui| app.matrix(ui, &current));
    assert!(app.net.write_key().is_none());
    let board = &app.work.matrix.board;
    assert_eq!(board.update, "2 changed · 0 skipped");
    let mut expected = current.clone();
    let m = &mut expected.definition.matrices[0];
    m.origin = Some(Origin::Manual);
    for col in &m.columns {
        m.variants[2]
            .cells
            .insert(col.clone(), CellIntent::Required);
    }
    let submitted = board.draft.as_ref().unwrap().save(&current).unwrap();
    assert_eq!(submitted.definition, expected.definition);
    assert_eq!(submitted.revision, 7);
    expected.target.revision = 8;
    click(&ctx, "Save 2 changes", |ui| app.matrix(ui, &current));
    exchange(
        &mut app,
        &listener,
        &format!("PUT /api/v1/targets/{}/definition", current.target.id),
        Some(json!(submitted)),
        &expected,
    )
    .await;
    assert!(!app.work.matrix.board.pending());
    assert_eq!(app.work.detail.as_deref(), Some(&expected));
}

#[test]
fn viewers_can_inspect_but_cannot_tick_and_stale_edits_require_review() {
    let ctx = Context::default();
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Viewer);
    let text = screen(&ctx, &mut app, &current);
    assert!(!text.iter().any(|s| s == "Tick all"));
    click(&ctx, "Open document", |ui| app.matrix(ui, &current));
    assert!(!app.work.matrix.board.pending());
    current.target.access = Access::Owner;
    app.work.detail = Some(Arc::new(current.clone()));
    click(&ctx, "Open document", |ui| app.matrix(ui, &current));
    assert_eq!(app.work.matrix.board.update, "2 changed · 0 skipped");
    current.target.revision += 1;
    current.definition.matrices.clear();
    app.work.detail = Some(Arc::new(current.clone()));
    let text = screen(&ctx, &mut app, &current);
    assert!(text.iter().any(|s| s.contains("out of date")));
    assert!(!text.iter().any(|s| s == "Save 2 changes"));
    click(&ctx, "Discard", |ui| app.matrix(ui, &current));
    assert!(!app.work.matrix.board.pending());
}

#[test]
fn frozen_light_opens_only_its_own_checks_and_log_links() {
    let ctx = Context::default();
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Operator);
    let run: Run = serde_json::from_value(json!({
        "id":Uuid::new_v4(),"target_id":current.target.id,"revision":4,
        "plan":{
            "revision":6, "target_id":current.target.id, "definition":current.definition,
            "obligations":[{"key":"doc","action":"open","behavior":"readable",
                "config":{"format":"csv","os":"linux"},"disposition":"selected"}],
            "assignments":[{"key":"a","case":"basic","checks":[{"key":"read","obligation":"doc"}]}]
        },
        "assessment":{
            "cells":[{"obligation":"doc","verdict":"pass"}],
            "checks":[
                {"key":"read","behavior":"readable","assignment_key":"a","step":"matched","actual":"mapped-value","verdict":"pass"},
                {"key":"other","behavior":"readable","assignment_key":"a","step":"unrelated","actual":"other-value","verdict":"fail"}
            ]
        },
        "jobs":[{"id":Uuid::new_v4(),"assignment_key":"a","host":"runner"}]
    })).unwrap();
    current.definition.matrices.clear();
    app.work.detail = Some(Arc::new(current.clone()));
    app.work.execution.selected = Some(run.id);
    app.work.execution.run = Some(Arc::new(run));
    app.work.matrix.frozen = true;
    let text = screen(&ctx, &mut app, &current);
    assert!(text.iter().any(|s| s.contains("Frozen r6")));
    assert!(!text.iter().any(|s| s == "Tick all"));
    click(&ctx, Light::Green.symbol(), |ui| app.matrix(ui, &current));
    let text = screen(&ctx, &mut app, &current).join("\n");
    for expected in ["Test case   basic", "Log context", "mapped-value"] {
        assert!(text.contains(expected), "{expected} absent in {text}");
    }
    assert!(!text.contains("other-value"));
    current.definition.cases[0].name = "Revised".into();
    let text = screen(&ctx, &mut app, &current);
    assert!(
        text.iter()
            .any(|s| s == "Working test case   basic   ·   r7")
    );
    current.definition.cases.clear();
    click(&ctx, "Frozen test case   basic   ·   r6", |ui| {
        app.matrix(ui, &current)
    });
    let text = screen(&ctx, &mut app, &current).join("\n");
    assert!(text.contains("Definition JSON"));
    assert!(!text.contains("Working test case"));
    assert!(text.contains("Log context"));
}

#[test]
fn gaps_lead_to_the_specific_missing_rule_or_case() {
    let ctx = Context::default();
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Operator);
    let table = &mut current.definition.matrices[0];
    table.variants[1]
        .cells
        .insert("behavior:public".into(), CellIntent::Required);
    let plan: Plan = serde_json::from_value(json!({
        "target_id":current.target.id,"revision":7,"definition":current.definition,
        "obligations":[
            {"key":"doc","action":"open","config":{"format":"csv","os":"linux"},
             "disposition":"unspecified"},
            {"key":"share","action":"publish","behavior":"public",
             "config":{"format":"pdf","os":"windows"},"disposition":"missing"}
        ]
    }))
    .unwrap();
    app.work.matrix.plan = Some(Arc::new(plan));
    app.work.detail = Some(Arc::new(current.clone()));
    click(&ctx, "Review 2 gaps", |ui| app.matrix(ui, &current));
    let text = screen(&ctx, &mut app, &current).join("\n");
    assert!(text.contains("Unspecified"));
    assert!(text.contains("+ Expected behavior for this cell"));
    click(&ctx, "Next gap", |ui| app.matrix(ui, &current));
    let text = screen(&ctx, &mut app, &current).join("\n");
    assert!(text.contains("Missing test case"));
    click(&ctx, "+ Test case", |ui| app.matrix(ui, &current));
    let editor = app.work.editor.as_ref().unwrap();
    assert_eq!(editor.kind, Kind::Case);
    let case = editor.draft.cases.last().unwrap();
    assert_eq!(case.when["os"], ["windows"]);
    assert_eq!(case.steps[0].behaviors, ["public"]);
}

fn visible_reference(ctx: &Context, app: &mut Session, current: &TargetDetail) -> String {
    let mut frame = ctx.run_ui(Default::default(), |ui| app.chat(ui, current));
    frame.textures_delta.clear();
    frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("Spec Matrices · r7") => {
                Some(t.galley.text().into())
            }
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn double_clicking_a_chat_selection_cannot_stage_a_tick() {
    let ctx = Context::default();
    let mut appearance = Appearance::read(None, &ctx);
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Owner);
    current.definition.agents = serde_json::from_value(json!([
        {"key":"guide","name":"Guide","role":"coordinator"}
    ]))
    .unwrap();
    app.work.detail = Some(Arc::new(current));
    app.work.chat.open = true;
    app.work.chat.agent = "guide".into();
    let mut draw = |ui: &mut Ui| app.render(ui, &mut appearance, "Fixture");
    click(&ctx, "Select for chat", &mut draw);
    crate::app::testing::clicks(&ctx, "?", 2, &mut draw);
    assert!(!app.work.matrix.board.page.picking);
    assert!(!app.work.matrix.pending());
    assert!(app.net.write_key().is_none());
    click(&ctx, "Tick all", |ui| {
        app.render(ui, &mut appearance, "Fixture")
    });
    assert!(app.work.matrix.pending());
}

#[tokio::test]
async fn selecting_a_filtered_row_or_cell_for_chat_does_not_change_ticks() {
    let ctx = Context::default();
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Owner);
    current.definition.agents = serde_json::from_value(json!([
        {"key":"guide","name":"Guide","role":"coordinator"}
    ]))
    .unwrap();
    app.work.detail = Some(Arc::new(current.clone()));
    screen(&ctx, &mut app, &current);
    app.work.matrix.board.filter = "PDF Windows".into();
    for (label, selection) in [("windows", "row basic"), ("?", "cell basic")] {
        click(&ctx, "Select for chat", |ui| app.matrix(ui, &current));
        assert!(app.work.matrix.board.page.picking);
        let text = screen(&ctx, &mut app, &current);
        assert!(!text.iter().any(|s| s == "Tick matches"));
        click(&ctx, "Open document", |ui| app.matrix(ui, &current));
        click(&ctx, label, |ui| app.matrix(ui, &current));
        assert!(!app.work.matrix.board.page.picking, "missed {label}");
        assert!(!app.work.matrix.pending());
        assert!(app.work.chat.open);
        assert!(app.net.write_key().is_none());
        let attached = visible_reference(&ctx, &mut app, &current);
        for value in [selection, "windows", "pdf"] {
            assert!(attached.contains(value), "{attached}");
        }
        assert_eq!(
            attached.contains("Expected behavior · public"),
            label == "?"
        );
    }
}

#[tokio::test]
async fn chat_reference_identifies_even_an_undecided_cell_without_sending() {
    let ctx = Context::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (mut app, mut current) = fixture(&ctx, &url, Access::Operator);
    current.definition.agents = serde_json::from_value(json!([
        {"key":"guide","name":"Guide","role":"coordinator"}
    ]))
    .unwrap();
    app.work.detail = Some(Arc::new(current.clone()));
    let board = &mut app.work.matrix.board;
    board.choose("basic".into());
    let config = current.definition.matrices[0].variants[1].config.clone();
    board.selected = Some((config.clone(), "behavior:public".into()));
    let focus = app.work.chat_view(&current);
    assert_eq!(focus.config, config);
    assert_eq!(focus.page, "matrix");
    assert_eq!(focus.kind, "cell");
    assert_eq!(focus.column, "behavior:public");
    assert_eq!(focus.key, "basic");
    assert!(focus.from.is_none() && focus.run_id.is_none());
    screen(&ctx, &mut app, &current);
    click(&ctx, "Ask about cell", |ui| app.matrix(ui, &current));
    assert_eq!(app.work.page, Page::Matrix);
    assert!(app.work.chat.open);
    assert_eq!(app.work.chat.agent, "guide");
    assert!(app.net.write_key().is_none());
    let reference = visible_reference(&ctx, &mut app, &current);
    for value in ["basic", "Expected behavior · public", "windows", "pdf"] {
        assert!(reference.contains(value), "{reference}");
    }
}

#[test]
fn wide_host_table_fits_the_default_window_and_pages_at_minimum_size() {
    let ctx = Context::default();
    let mut appearance = Appearance::read(None, &ctx);
    appearance.apply(&ctx);
    let (mut app, mut current) = fixture(&ctx, "http://127.0.0.1:0", Access::Operator);
    let m = &mut current.definition.matrices[0];
    m.description = "Across all hosts".into();
    m.dimensions
        .extend(["host".into(), "mode".into(), "role".into()]);
    m.columns
        .extend((1..=6).map(|n| format!("action:step-{n}")));
    let mut row = m.variants[0].clone();
    m.variants = (1..=11)
        .map(|n| {
            row.config.insert("host".into(), format!("host-{n}"));
            row.clone()
        })
        .collect();
    app.work.matrix.plan = Some(Arc::new(Plan {
        target_id: current.target.id,
        revision: 7,
        definition: current.definition.clone(),
        ..Default::default()
    }));
    app.work.detail = Some(Arc::new(current));
    for (size, paged) in [
        (egui::vec2(850., 580.), true),
        (egui::vec2(1220., 826.), false),
    ] {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            app.render(ui, &mut appearance, "http://127.0.0.1:0");
        });
        frame.textures_delta.clear();
        let text = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(text.contains(&"host-1"));
        assert_eq!(text.contains(&"host-11"), !paged);
        assert_eq!(text.contains(&"step-6"), !paged);
        assert_eq!(text.contains(&"Tick page"), paged);
    }
}
