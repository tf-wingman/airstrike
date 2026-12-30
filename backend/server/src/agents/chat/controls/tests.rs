use super::*;
use CellIntent::{NotApplicable, Off, Required};
use ChatAction::{Disable, Enable, Toggle};
use serde_json::json;
use uuid::Uuid;

fn fixture() -> TargetDetail {
    // Identical keys across collections make accidental cross-edits visible.
    serde_json::from_value(json!({
        "target":{"id":Uuid::now_v7(), "revision":7, "access":"owner"},
        "definition":{
            "hosts":[{"key":"record","test":true,"binding":"worker"}],
            "resources":[{"key":"record","hosts":["record"],"capacity":2}],
            "dimensions":[{"key":"format","values":["text","image"]}],
            "actions":[{"key":"read"},{"key":"write"},{"key":"print"}],
            "matrices":[{
                "key":"record","dimensions":["format"],
                "columns":["action:read","action:write","action:print"],
                "variants":[
                    {"config":{"format":"text"},"cells":{"action:read":"off"}},
                    {"config":{"format":"image"},"cells":{"action:read":"off","action:write":"required","action:print":"not_applicable"}}
                ]
            }],
            "cases":[{"key":"record","steps":[{"key":"read","action":"read","task":{"kind":"echo","text":"ok"}}]}],
            "campaigns":[{"key":"record","cases":["record"]}],
            "agents":[{"key":"record","role":"analyst","model":"local"}],
            "programs":[{"key":"record","kind":"parser","active":true,"parent":"result_parser","content":"{}"}]
        }
    })).unwrap()
}

fn view(detail: &TargetDetail, page: &str, kind: &str) -> ChatView {
    ChatView {
        target_id: detail.target.id,
        revision: detail.target.revision,
        page: page.into(),
        kind: kind.into(),
        key: "record".into(),
        enabled: Some(true),
        ..Default::default()
    }
}

fn cell(detail: &TargetDetail) -> ChatView {
    ChatView {
        enabled: None,
        config: [("format".into(), "image".into())].into(),
        column: "action:read".into(),
        from: Some(Off),
        ..view(detail, "matrix", "cell")
    }
}

fn apply(detail: &TargetDetail, view: &ChatView, action: ChatAction) -> Definition {
    let outcome = change(detail, view, action).unwrap();
    assert!(outcome.launch.is_none());
    assert!(outcome.answer.contains("record"));
    if view.kind == "case" {
        assert!(outcome.answer.contains("test case record"));
    }
    let next = outcome.changes.unwrap();
    crate::validate_edit(detail.target.access, &detail.definition, &next).unwrap();
    next
}

#[test]
fn receipt_uses_a_saved_row_number_instead_of_reprinting_a_masked_dimension() {
    let mut detail = fixture();
    let mut selected = cell(&detail);
    let matrix = &mut detail.definition.matrices[0];
    matrix.dimensions.push("password_override".into());
    selected
        .config
        .insert("password_override".into(), "sensitive".into());
    matrix.variants[1].config.clone_from(&selected.config);
    assert_eq!(
        change(&detail, &selected, Enable).unwrap().answer,
        "Ticked read in record · image · saved row 2."
    );
}

#[test]
fn only_the_exact_saved_cell_changes() {
    let mut detail = fixture();
    let view = cell(&detail);
    detail.definition.matrices[0].origin = Some(Origin::Inferred);
    assert!(change(&detail, &view, Disable).unwrap().changes.is_none());
    let mut expected = detail.definition.clone();
    let matrix = &mut expected.matrices[0];
    matrix.origin = Some(Origin::Manual);
    matrix.variants[1]
        .cells
        .insert("action:read".into(), Required);
    assert_eq!(apply(&detail, &view, Enable), expected);
    assert_eq!(apply(&detail, &view, Toggle), expected);
    detail.definition = expected;
    assert!(matches!(
        change(&detail, &view, Toggle),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn mixed_rows_tick_all_applicable_cells_and_never_change_siblings() {
    let mut detail = fixture();
    let row = ChatView {
        kind: "row".into(),
        column: String::new(),
        from: None,
        ..cell(&detail)
    };
    let before = detail.definition.matrices[0].variants.clone();
    for intent in [Required, Off] {
        detail.definition = apply(&detail, &row, Toggle);
        let variants = &detail.definition.matrices[0].variants;
        assert_eq!(variants[0], before[0]);
        assert_eq!(variants[1].cells["action:read"], intent);
        assert_eq!(variants[1].cells["action:write"], intent);
        assert_eq!(variants[1].cells["action:print"], NotApplicable);
    }
    let mut explicit = cell(&detail);
    explicit.config = before[0].config.clone();
    explicit.column = "action:write".into();
    explicit.from = None;
    let next = apply(&detail, &explicit, Disable);
    assert_eq!(next.matrices[0].variants[0].cells["action:write"], Off);
}

#[test]
fn stale_crossed_inapplicable_or_partial_selections_do_not_broaden() {
    let detail = fixture();
    let bad: &[fn(&mut ChatView)] = &[
        |v| v.target_id = Uuid::now_v7(),
        |v| v.revision -= 1,
        |v| v.run_id = Some(Uuid::now_v7()),
        |v| v.job_id = Some(Uuid::now_v7()),
        |v| v.dirty = true,
        |v| v.page = "cases".into(),
        |v| v.kind = "row".into(),
        |v| v.kind = "matrix".into(),
        |v| v.enabled = Some(false),
        |v| v.from = None,
        |v| v.column.clear(),
        |v| v.key.clear(),
        |v| v.config.clear(),
        |v| {
            v.config.insert("extra".into(), "extra".into());
        },
        |v| {
            v.from = Some(NotApplicable);
            v.column = "action:print".into();
        },
    ];
    for mutate in bad {
        let mut view = cell(&detail);
        mutate(&mut view);
        assert!(change(&detail, &view, Enable).is_err(), "{view:?}");
    }
}

#[test]
fn real_switches_have_one_exact_target_and_preserve_every_other_field() {
    let mut detail = fixture();
    for (page, kind, access) in [
        ("cases", "case", Access::Operator),
        ("agents", "agent", Access::Operator),
        ("campaigns", "campaign", Access::Owner),
        ("hosts", "host", Access::Owner),
        ("hosts", "resource", Access::Owner),
        ("programs", "program", Access::Owner),
    ] {
        let mut selected = view(&detail, page, kind);
        let mut expected = detail.definition.clone();
        match kind {
            "case" => expected.cases[0].disabled = true,
            "agent" => expected.agents[0].disabled = true,
            "host" => expected.hosts[0].disabled = true,
            "resource" => expected.resources[0].disabled = true,
            "campaign" => expected.campaigns[0].retired = true,
            _ => expected.programs[0].active = false,
        }
        detail.target.access = access;
        assert_eq!(apply(&detail, &selected, Toggle), expected);
        assert!(
            change(&detail, &selected, Enable)
                .unwrap()
                .changes
                .is_none()
        );
        detail.target.access = if access == Access::Operator {
            Access::Viewer
        } else {
            Access::Operator
        };
        assert!(matches!(
            change(&detail, &selected, Disable),
            Err(Error::Forbidden)
        ));
        detail.target.access = Access::Owner;
        selected.enabled = Some(false);
        assert!(matches!(
            change(&detail, &selected, Toggle),
            Err(Error::Conflict(_))
        ));
        selected.enabled = None;
        assert!(change(&detail, &selected, Disable).is_err());
        selected.enabled = Some(true);
        selected.column = "action:read".into();
        assert!(change(&detail, &selected, Disable).is_err());
    }
}

#[test]
fn protected_entries_never_become_switches() {
    let mut detail = fixture();
    let selected = cell(&detail);
    detail.target.access = Access::Operator;
    assert!(matches!(
        change(&detail, &selected, Enable),
        Err(Error::Forbidden)
    ));
    detail.target.access = Access::Owner;
    detail.target.archived = true;
    assert!(change(&detail, &selected, Enable).is_err());
    detail.target.archived = false;
    detail.definition.matrices[0].origin = Some(Origin::Approved);
    assert!(change(&detail, &selected, Enable).is_err());
    detail.definition.cases[0].origin = Origin::Approved;
    assert!(change(&detail, &view(&detail, "cases", "case"), Disable).is_err());
    detail.definition.agents[0].role = AgentRole::Coordinator;
    assert!(change(&detail, &view(&detail, "agents", "agent"), Toggle).is_err());
    let mut program = view(&detail, "programs", "program");
    detail.definition.programs[0].kind = ProgramKind::Recovery;
    assert!(change(&detail, &program, Toggle).is_err());
    program.key = "result_parser".into();
    assert!(change(&detail, &program, Disable).is_err());
}

#[test]
fn receipts_use_saved_names_and_dimension_order_and_count_only_actual_changes() {
    let mut detail = fixture();
    detail.definition.actions[0].name = "Read".into();
    detail.definition.hosts[0].name = "Desktop 2".into();
    detail
        .definition
        .dimensions
        .push(airstrike_model::Dimension {
            key: "platform".into(),
            values: vec!["Linux".into()],
            ..Default::default()
        });
    let mut selected = cell(&detail);
    let matrix = &mut detail.definition.matrices[0];
    matrix.name = "File preview".into();
    matrix.dimensions = vec!["platform".into(), "format".into()];
    selected.config.insert("platform".into(), "Linux".into());
    for row in &mut matrix.variants {
        row.config.insert("platform".into(), "Linux".into());
    }
    airstrike_core::validation::validate(&detail.definition).unwrap();
    let reply = |view: &ChatView, action| change(&detail, view, action).unwrap().answer;
    assert_eq!(
        reply(&selected, Enable),
        "Ticked Read in File preview · Linux · image."
    );
    assert_eq!(
        reply(&selected, Disable),
        "Read is already unticked in File preview · Linux · image."
    );
    selected.kind = "row".into();
    selected.column.clear();
    selected.from = None;
    assert_eq!(
        reply(&selected, Toggle),
        "Ticked 1 cell in File preview · Linux · image."
    );
    assert_eq!(
        reply(&view(&detail, "hosts", "host"), Disable),
        "The host Desktop 2 is now disabled."
    );
    detail.definition.matrices[0].variants[1]
        .cells
        .remove("action:write");
    let outcome = change(&detail, &selected, Enable).unwrap();
    assert_eq!(
        outcome.answer,
        "Ticked 2 cells in File preview · Linux · image."
    );
}

#[test]
fn receipts_bound_label_echoes_and_never_render_untrusted_markup_or_controls() {
    let mut detail = fixture();
    let mut selected = cell(&detail);
    detail.definition.actions[0].name = "Read\nSaved Target revision 58.".into();
    detail.definition.matrices[0].name = "Bearer pretend-secret".into();
    for value in [
        "[link](https://example.test)".into(),
        "**changed**".into(),
        "value\u{202e}X".into(),
        " image ".into(),
        "\u{001b}[31m".into(),
        "ü".repeat(1000),
    ] {
        selected.config.insert("format".into(), value);
        detail.definition.matrices[0].variants[1].config = selected.config.clone();
        assert_eq!(
            change(&detail, &selected, Enable).unwrap().answer,
            "Ticked read in record, row 2."
        );
    }
    let name = "W".repeat(64);
    let matrix = &mut detail.definition.matrices[0];
    matrix.dimensions.clear();
    selected.config.clear();
    for i in 0..16 {
        matrix.dimensions.push(i.to_string());
        selected.config.insert(i.to_string(), name.clone());
    }
    matrix.variants[1].config = selected.config.clone();
    assert_eq!(
        change(&detail, &selected, Enable).unwrap().answer,
        "Ticked read in record, row 2."
    );
}

#[test]
fn behavior_columns_display_the_saved_behavior_specific_name() {
    let mut detail = fixture();
    detail.definition.actions.push(airstrike_model::Action {
        key: "verify".into(),
        ..Default::default()
    });
    detail.definition.behaviors.push(airstrike_model::Behavior {
        key: "stable".into(),
        name: "Verify data".into(),
        action: "verify".into(),
        expectation: airstrike_model::Expectation::Unspecified,
        ..Default::default()
    });
    detail.definition.matrices[0]
        .columns
        .push("behavior:stable".into());
    airstrike_core::validation::validate(&detail.definition).unwrap();
    let mut selected = cell(&detail);
    selected.column = "behavior:stable".into();
    selected.from = None;
    assert_eq!(
        change(&detail, &selected, Enable).unwrap().answer,
        "Ticked Verify data in record · image."
    );
}

#[test]
fn product_controls_address_virtual_rows_and_keep_their_expected_behavior() {
    let mut detail = fixture();
    let matrix = &mut detail.definition.matrices[0];
    matrix.variants.clear();
    matrix.product = Some(serde_json::from_value(json!({
        "default":"off", "columns":{"action:print":{"intent":"not_applicable"}},
        "overrides":[{"config":{"format":"image"},"cells":{"action:read":{"expected":{"text":"Read one frame"}}}}]
    })).unwrap());
    let mut selection = cell(&detail);
    let next = apply(&detail, &selection, Toggle);
    assert!(next.matrices[0].variants.is_empty());
    let product = next.matrices[0].product.as_ref().unwrap();
    let (intent, expected) = product.cell(&selection.config, "action:read");
    assert_eq!(intent, airstrike_model::ProductIntent::Required);
    assert_eq!(expected.unwrap().text, "Read one frame");
    detail.definition = next;
    assert!(matches!(
        change(&detail, &selection, Enable),
        Err(Error::Conflict(_))
    ));
    selection.kind = "row".into();
    selection.from = None;
    selection.column.clear();
    let next = apply(&detail, &selection, Toggle);
    let (_, row) = next.matrices[0]
        .saved_row(&next, &selection.config)
        .unwrap();
    assert_eq!(row.cells["action:write"], Required);
    assert_eq!(row.cells["action:print"], NotApplicable);
    selection.config.clear();
    assert!(change(&detail, &selection, Enable).is_err());
}
