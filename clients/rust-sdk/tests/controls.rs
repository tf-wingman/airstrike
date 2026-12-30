use airstrike_sdk::{
    control_preview,
    model::{Access, CellIntent, ChatAction::*, ChatView, Origin, ProgramKind, TargetDetail},
};
use serde_json::json;
use uuid::Uuid;

fn setup() -> (TargetDetail, ChatView) {
    let id = Uuid::now_v7();
    let detail = serde_json::from_value(json!({
        "target":{"id":id,"access":"owner","revision":3},
        "definition":{
            "agents":[{"key":"lead","role":"coordinator"},{"key":"item","role":"analyst"}],
            "hosts":[{"key":"item"}],
            "resources":[{"key":"item"}],
            "cases":[{"key":"item"}],
            "campaigns":[{"key":"item"}],
            "programs":[{"key":"item","parent":"result_parser","kind":"parser","active":true}],
            "matrices":[{
                "key":"item","dimensions":["role"],"columns":["action:a","action:b","action:c","action:d"],
                "variants":[{"config":{"role":"editor"},"cells":{"action:a":"off","action:b":"required","action:c":"not_applicable"}}]
            }]
        }
    })).unwrap();
    let view = ChatView {
        target_id: id,
        revision: 3,
        page: "matrix".into(),
        kind: "cell".into(),
        key: "item".into(),
        config: [("role".into(), "editor".into())].into(),
        column: "action:a".into(),
        from: Some(CellIntent::Off),
        ..Default::default()
    };
    (detail, view)
}

#[test]
fn cells_report_no_ops_and_explicit_decisions_on_undecided_cells() {
    let (mut detail, mut view) = setup();
    let original = detail.clone();
    assert_eq!(
        control_preview(&detail, "lead", &view, Toggle).unwrap(),
        "Tick this cell. Currently unticked."
    );
    assert_eq!(
        control_preview(&detail, "lead", &view, Disable).unwrap(),
        "No change. Currently unticked."
    );
    view.column = "action:d".into();
    view.from = None;
    assert_eq!(
        control_preview(&detail, "lead", &view, Disable).unwrap(),
        "Untick this cell. Currently undecided."
    );
    assert_eq!(detail, original);
    detail.definition.matrices[0].origin = Some(Origin::Inferred);
    assert!(
        control_preview(&detail, "lead", &view, Enable)
            .unwrap()
            .contains("manual")
    );
    detail.definition.matrices[0].origin = Some(Origin::Approved);
    assert!(control_preview(&detail, "lead", &view, Enable).is_err());
}

#[test]
fn mixed_rows_toggle_on_and_skip_inapplicable_cells() {
    let (mut detail, mut view) = setup();
    view.kind = "row".into();
    view.from = None;
    view.column.clear();
    let preview = control_preview(&detail, "lead", &view, Toggle).unwrap();
    assert_eq!(
        preview,
        "Tick 2 cells in this row. 1 ticked, 1 unticked, 1 undecided, 1 skipped."
    );
    assert!(
        control_preview(&detail, "lead", &view, Disable)
            .unwrap()
            .starts_with("Untick 2 cells")
    );
    let cells = &mut detail.definition.matrices[0].variants[0].cells;
    cells.insert("action:a".into(), CellIntent::Required);
    cells.insert("action:d".into(), CellIntent::Required);
    assert!(
        control_preview(&detail, "lead", &view, Toggle)
            .unwrap()
            .starts_with("Untick 3 cells")
    );
    detail.definition.matrices[0].columns = vec!["action:c".into()];
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
}

#[test]
fn previews_require_current_saved_controls_and_an_enabled_coordinator() {
    let (mut detail, view) = setup();
    let bad: &[fn(&mut ChatView)] = &[
        |v| v.target_id = Uuid::now_v7(),
        |v| v.revision -= 1,
        |v| v.run_id = Some(Uuid::now_v7()),
        |v| v.job_id = Some(Uuid::now_v7()),
        |v| v.dirty = true,
        |v| v.key = "other".into(),
        |v| v.config.clear(),
        |v| v.page = "cases".into(),
        |v| v.kind = "row".into(),
        |v| v.from = None,
        |v| v.enabled = Some(true),
        |v| v.column.clear(),
        |v| {
            v.column = "action:c".into();
            v.from = Some(CellIntent::NotApplicable);
        },
    ];
    for change in bad {
        let mut invalid = view.clone();
        change(&mut invalid);
        assert!(
            control_preview(&detail, "lead", &invalid, Toggle).is_err(),
            "{invalid:?}"
        );
    }
    for name in ["item", "removed"] {
        assert!(control_preview(&detail, name, &view, Toggle).is_err());
    }
    detail.definition.agents[0].disabled = true;
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    detail.definition.agents[0].disabled = false;
    detail.target.archived = true;
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    detail.target.archived = false;
    detail.target.access = Access::Operator;
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
}

#[test]
fn switches_respect_the_same_role_boundaries_and_protections_as_direct_chat() {
    let (mut detail, mut view) = setup();
    view.column.clear();
    view.config.clear();
    view.from = None;
    for (page, kind, verb, operator) in [
        ("cases", "case", "Disable this test case.", true),
        ("agents", "agent", "Suspend", true),
        ("hosts", "host", "Disable", false),
        ("hosts", "resource", "Disable", false),
        ("campaigns", "campaign", "Retire", false),
        ("programs", "program", "Deactivate", false),
    ] {
        view.page = page.into();
        view.kind = kind.into();
        detail.target.access = Access::Owner;
        view.enabled = Some(false);
        assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
        view.enabled = Some(true);
        assert!(
            control_preview(&detail, "lead", &view, Enable)
                .unwrap()
                .starts_with("No change.")
        );
        assert!(
            control_preview(&detail, "lead", &view, Toggle)
                .unwrap()
                .starts_with(verb)
        );
        detail.target.access = Access::Operator;
        assert_eq!(
            control_preview(&detail, "lead", &view, Toggle).is_ok(),
            operator
        );
        detail.target.access = Access::Viewer;
        assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    }
    detail.target.access = Access::Owner;
    detail.definition.programs[0].kind = ProgramKind::Recovery;
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    detail.definition.programs[0].kind = ProgramKind::Parser;
    detail.definition.programs[0].parent.clear();
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    view.kind = "case".into();
    view.page = "cases".into();
    detail.definition.cases[0].origin = Origin::Approved;
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
    view.kind = "agent".into();
    view.page = "agents".into();
    view.key = "lead".into();
    assert!(control_preview(&detail, "lead", &view, Toggle).is_err());
}
