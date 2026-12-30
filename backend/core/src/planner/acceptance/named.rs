use super::*;
use airstrike_model::{CellIntent, ConfigurationSlice, Coverage, Dimension, MatrixVariant};
use serde_json::json;

fn editing() -> TargetDetail {
    let mut detail = documents();
    detail.definition.matrices = serde_json::from_value(json!([
        {"key":"editing","dimensions":["role","platform"],
         "columns":["action:save","action:reopen"],"variants":[
            {"config":{"platform":"linux","role":"editor"},"cells":{"action:save":"required","action:reopen":"off"}},
            {"config":{"platform":"linux","role":"viewer"},"cells":{"action:save":"required","action:reopen":"required"}},
            {"config":{"platform":"macos","role":"viewer"},"cells":{"action:reopen":"not_applicable"}}
        ]},
        {"key":"permissions","dimensions":["platform","role"],
         "columns":["behavior:deny","behavior:preserved"],"variants":[
            {"config":{"platform":"linux","role":"viewer"},"cells":{"behavior:deny":"required","behavior:preserved":"off"}}
        ]}
    ])).unwrap();
    detail
}

#[test]
fn union_ticked_actions_and_behaviors_once_and_keep_the_authored_snapshot() {
    let mut detail = editing();
    let base = compile(&detail, &Default::default()).unwrap();
    assert_eq!(base.obligations.len(), 3);
    assert_eq!(count(&base, Disposition::Selected), 3);
    assert_eq!(base.assignments.len(), 2);
    assert_eq!(base.assignments[0].checks.len(), 1);
    assert_eq!(base.assignments[0].checks[0].behavior, "accept");
    assert_eq!(base.assignments[1].checks.len(), 2);
    assert_eq!(base.assignments[1].checks[0].behavior, "deny");
    assert_eq!(base.assignments[1].checks[1].behavior, "preserved");
    let rerun = subset(&base, &base.assignments[1].key).unwrap();
    assert_eq!(count(&rerun, Disposition::Selected), 2);
    detail.definition.matrices[0].variants.reverse();
    detail.definition.matrices[0].columns.reverse();
    detail.definition.matrices[0].dimensions.reverse();
    detail.definition.matrices.reverse();
    let reordered = compile(&detail, &Default::default()).unwrap();
    assert_eq!(reordered.digest, base.digest);
    assert_eq!(reordered.definition, detail.definition);
    for matrix in &mut detail.definition.matrices {
        matrix.variants.clear();
    }
    let empty = compile(&detail, &Default::default()).unwrap();
    assert!(empty.assignments.is_empty() && empty.obligations.is_empty());
    assert_ne!(empty.digest, base.digest);
}

#[test]
fn matrix_scope_preserves_only_local_ticks_on_shared_rows() {
    let mut detail = editing();
    let scope = LaunchScope {
        matrix: Some("permissions".into()),
        ..Default::default()
    };
    let plan = compile(&detail, &scope).unwrap();
    assert_eq!(plan.definition, detail.definition);
    assert_eq!(plan.scope, scope);
    assert_eq!(plan.obligations.len(), 1);
    assert_eq!(plan.assignments.len(), 1);
    let job = &plan.assignments[0];
    assert_eq!(job.checks.len(), 1);
    assert_eq!(job.checks[0].behavior, "deny");
    assert_eq!(subset(&plan, &job.key).unwrap().scope.matrix, scope.matrix);

    // The other matrix still requires both behaviors for this exact row.
    detail.definition.matrices[1].variants[0]
        .cells
        .insert("behavior:deny".into(), CellIntent::Off);
    let empty = compile(&detail, &scope).unwrap();
    assert!(empty.assignments.is_empty() && empty.obligations.is_empty());
    let union = compile(&detail, &Default::default()).unwrap();
    assert_eq!(count(&union, Disposition::Selected), 3);

    // Even when the work coincides, the reviewed scope is part of the plan.
    let same = compile(
        &detail,
        &LaunchScope {
            matrix: Some("editing".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(same.assignments, union.assignments);
    assert_ne!(same.digest, union.digest);
}

#[test]
fn unknown_and_empty_matrix_keys_cannot_launch_the_entire_target() {
    for detail in [editing(), documents()] {
        for key in ["", "missing", "Editing", " editing "] {
            let scope = LaunchScope {
                matrix: Some(key.into()),
                ..Default::default()
            };
            assert_eq!(
                compile(&detail, &scope).unwrap_err(),
                "Unknown launch matrix"
            );
        }
    }
}

#[test]
fn numbered_slices_and_other_selectors_intersect_the_selected_matrix() {
    let detail = editing();
    let mut scope = LaunchScope {
        matrix: Some("permissions".into()),
        slice: Some(ConfigurationSlice { number: 1, rows: 1 }),
        ..Default::default()
    };
    let plan = compile(&detail, &scope).unwrap();
    assert_eq!(plan.configuration_range.unwrap().total, 1);
    assert_eq!(plan.assignments[0].config["role"], "viewer");
    scope.slice.as_mut().unwrap().number = 2;
    assert!(
        compile(&detail, &scope)
            .unwrap_err()
            .contains("between 1 and 1")
    );
    scope.matrix = Some("editing".into());
    scope.campaign = "viewer".into();
    scope.slice.as_mut().unwrap().number = 1;
    let viewer = compile(&detail, &scope).unwrap();
    assert_eq!(viewer.configuration_range.unwrap().total, 2);
    assert_eq!(viewer.assignments[0].config["role"], "viewer");
    scope.host = "linux-b".into();
    let pinned = compile(&detail, &scope).unwrap();
    assert_eq!(pinned.configuration_range.unwrap().total, 1);
    assert_eq!(pinned.assignments[0].hosts, ["linux-b"]);
    scope.slice = None;
    scope.when.insert("role".into(), vec!["editor".into()]);
    assert!(compile(&detail, &scope).unwrap().assignments.is_empty());
    scope.when.clear();
    scope.policy = Some(Coverage::Regression);
    assert!(compile(&detail, &scope).unwrap().assignments.is_empty());
}

#[test]
fn prerequisites_cannot_borrow_ticks_from_another_matrix() {
    let mut detail = editing();
    let scope = LaunchScope {
        matrix: Some("permissions".into()),
        ..Default::default()
    };
    let cells = &mut detail.definition.matrices[1].variants[0].cells;
    cells.insert("behavior:deny".into(), CellIntent::Off);
    cells.insert("behavior:preserved".into(), CellIntent::Required);
    detail.definition.cases[0].steps[1]
        .requires
        .push("decision".into());
    compile(&detail, &Default::default()).unwrap();
    let error = compile(&detail, &scope).unwrap_err();
    assert!(
        error.contains("decision")
            && error.contains("ticked")
            && error.contains("expected behavior for this configuration")
    );

    detail.definition.cases[0].steps[1].requires.clear();
    let mut prepare = detail.definition.cases[0].clone();
    prepare.key = "prepare".into();
    prepare.steps.truncate(1);
    detail.definition.cases[0]
        .requires
        .push(prepare.key.clone());
    detail.definition.cases.push(prepare);
    compile(&detail, &Default::default()).unwrap();
    let error = compile(&detail, &scope).unwrap_err();
    assert!(error.contains("prerequisite assertion") && error.contains("prepare"));
}

#[test]
fn independent_tables_keep_their_axes_placements_and_coverage_gaps() {
    let mut detail = editing();
    let export: airstrike_model::Definition = serde_json::from_value(json!({
        "dimensions":[{"key":"format","values":["pdf","text","html","csv","raw"]}],
        "actions":[{"key":"export"}],
        "behaviors":[{"key":"exported","action":"export","check":{"field":"exit_code","value":"0"}}],
        "matrices":[{"key":"export","dimensions":["format"],"columns":["action:export"],"variants":[
            {"config":{"format":"pdf"},"cells":{"action:export":"required"}},
            {"config":{"format":"text"},"cells":{"action:export":"required"}},
            {"config":{"format":"html"},"cells":{"action:export":"required"}},
            {"config":{"format":"csv"},"cells":{"action:export":"required"}},
            {"config":{"format":"raw"},"cells":{"action:export":"off"}}
        ]}],
        "exclusions":[
            {"key":"unsupported","invalid":true,"reason":"Unsupported","when":{"format":["text"]}},
            {"key":"skip","reason":"Deferred","when":{"format":["html"]}}
        ],
        "cases":[
            {"key":"pdf","when":{"format":["pdf"]},"steps":[{
                "key":"download","action":"export","behaviors":["exported"],
                "task":{"kind":"command","command":"pdf"}
            }]},
            {"key":"csv","disabled":true,"when":{"format":["csv"]},"steps":[{
                "key":"download","action":"export","behaviors":["exported"],
                "task":{"kind":"command","command":"csv"}
            }]}
        ]
    })).unwrap();
    let def = &mut detail.definition;
    def.dimensions.extend(export.dimensions);
    def.actions.extend(export.actions);
    def.behaviors.extend(export.behaviors);
    def.matrices.extend(export.matrices);
    def.exclusions.extend(export.exclusions);
    def.cases.extend(export.cases);
    let plan = compile(&detail, &Default::default()).unwrap();
    assert_eq!(plan.obligations.len(), 7);
    assert_eq!(count(&plan, Disposition::Selected), 4);
    assert_eq!(count(&plan, Disposition::Excluded), 1);
    assert_eq!(count(&plan, Disposition::Invalid), 1);
    assert_eq!(count(&plan, Disposition::Missing), 1);
    let mut scope = LaunchScope {
        host: "mac".into(),
        ..Default::default()
    };
    let pinned = compile(&detail, &scope).unwrap();
    assert_eq!(pinned.assignments.len(), 1);
    assert_eq!(pinned.assignments[0].case, "pdf");
    assert_eq!(pinned.assignments[0].hosts, ["mac"]);
    assert_eq!(
        pinned.assignments[0].config,
        [("format".into(), "pdf".into())].into()
    );
    scope.campaign = "viewer".into();
    assert!(compile(&detail, &scope).unwrap().assignments.is_empty());
    scope.host = "linux-a".into();
    let viewer = compile(&detail, &scope).unwrap();
    assert_eq!(viewer.assignments.len(), 1);
    assert_eq!(viewer.assignments[0].case, "roundtrip");
    assert_eq!(viewer.assignments[0].hosts, ["linux-a"]);
}

#[test]
fn required_but_undefined_expectations_remain_visible_gaps() {
    let mut detail = documents();
    detail.definition.actions.push(airstrike_model::Action {
        key: "publish".into(),
        ..Default::default()
    });
    detail.definition.behaviors[0].expectation = airstrike_model::Expectation::NotApplicable;
    detail.definition.matrices = serde_json::from_value(json!([{
        "key":"gaps","columns":["action:publish","action:reopen","behavior:accept","behavior:deny"],
        "variants":[{"config":{},"cells":{"action:publish":"required","action:reopen":"required",
            "behavior:accept":"required","behavior:deny":"required"}}]
    }]))
    .unwrap();
    let plan = compile(&detail, &Default::default()).unwrap();
    assert_eq!(count(&plan, Disposition::Unspecified), 4);
    assert!(plan.assignments.is_empty());
    assert_eq!(
        plan.obligations
            .iter()
            .filter(|o| o.behavior.is_empty())
            .count(),
        2
    );
}

#[test]
fn eleven_explicit_host_variants_pin_one_assignment_each_without_extra_axes() {
    let names: Vec<_> = (0..11).map(|i| format!("worker-{i}")).collect();
    let hosts: Vec<_> = names
        .iter()
        .map(|id| json!({"key":id,"test":true,"binding":id,"platform":"linux"}))
        .collect();
    let variants: Vec<_> = names
        .iter()
        .map(|id| json!({"config":{"host":id},"cells":{"action:smoke":"required"}}))
        .collect();
    let mut detail: TargetDetail = serde_json::from_value(json!({"definition":{
        "hosts":hosts,
        "dimensions":[{"key":"host","values":names},{"key":"platform","values":["linux","macos"]}],
        "actions":[{"key":"smoke"}],
        "behaviors":[{"key":"mounted","action":"smoke","check":{"field":"exit_code","value":"0"}}],
        "matrices":[{"key":"smoke","dimensions":["host"],"columns":["action:smoke"],"variants":variants}],
        "cases":[{"key":"smoke","steps":[{"key":"run","action":"smoke","behaviors":["mounted"],
            "task":{"kind":"command","command":"smoke"}}]}]
    }})).unwrap();
    // Unused axes would make a Cartesian product too large even to count.
    for i in 0..32 {
        detail.definition.dimensions.push(Dimension {
            key: format!("axis-{i}"),
            values: vec!["x".into(), "y".into()],
            ..Default::default()
        });
    }
    let plan = compile(&detail, &Default::default()).unwrap();
    assert!(!plan.truncated);
    assert_eq!(plan.assignments.len(), 11);
    assert_eq!(count(&plan, Disposition::Selected), 11);
    for (job, host) in plan.assignments.iter().zip(&names) {
        assert_eq!(job.hosts, [host.as_str()]);
        assert_eq!(job.config["host"], *host);
    }
    let pinned = LaunchScope {
        host: names[9].clone(),
        ..Default::default()
    };
    let narrow = compile(&detail, &pinned).unwrap();
    assert_eq!(narrow.assignments.len(), 1);
    assert_eq!(narrow.assignments[0], plan.assignments[9]);
    let end = LaunchScope {
        slice: Some(ConfigurationSlice { number: 3, rows: 5 }),
        ..Default::default()
    };
    let last = compile(&detail, &end).unwrap();
    assert_eq!(last.configuration_range.unwrap().total, 11);
    assert_eq!(last.assignments, [plan.assignments[10].clone()]);
}

#[test]
fn dependencies_may_restore_scoped_checks_but_cannot_activate_unticked_steps() {
    let mut detail = editing();
    let scope = LaunchScope {
        behaviors: vec!["preserved".into()],
        ..Default::default()
    };
    detail.definition.cases[0].steps[1]
        .requires
        .push("decision".into());
    let plan = compile(&detail, &scope).unwrap();
    assert_eq!(plan.assignments[0].checks.len(), 2);
    for matrix in &mut detail.definition.matrices {
        for MatrixVariant { cells, .. } in &mut matrix.variants {
            cells.retain(|k, _| k != "behavior:deny" && k != "action:save");
        }
    }
    let error = compile(&detail, &scope).unwrap_err();
    assert!(
        error.contains("decision")
            && error.contains("ticked")
            && error.contains("expected behavior for this configuration")
    );
    let mut prepare = detail.definition.cases[0].clone();
    prepare.key = "prepare".into();
    prepare.steps.truncate(1);
    detail.definition.cases[0].steps[1].requires.clear();
    detail.definition.cases[0]
        .requires
        .push(prepare.key.clone());
    detail.definition.cases.push(prepare);
    assert!(compile(&detail, &scope).unwrap_err().contains("prepare"));
}

#[test]
fn a_shared_boundary_uses_only_the_dimensions_and_subsets_requesting_that_cell() {
    let mut detail = editing();
    detail.definition.dimensions[1].values = ["guest", "editor", "viewer", "admin"]
        .map(String::from)
        .into();
    detail.definition.matrices[1]
        .values
        .insert("role".into(), vec!["editor".into(), "viewer".into()]);
    let boundary = LaunchScope {
        policy: Some(Coverage::Boundary),
        ..Default::default()
    };
    let plan = compile(&detail, &boundary).unwrap();
    assert_eq!(count(&plan, Disposition::Selected), 1);
    assert_eq!(plan.assignments[0].checks[0].behavior, "deny");
    detail.definition.matrices[1].variants[0]
        .cells
        .insert("behavior:deny".into(), CellIntent::Off);
    let inside = compile(&detail, &boundary).unwrap();
    assert!(inside.assignments.is_empty());
}

#[test]
fn a_large_unrelated_table_cannot_prevent_a_focused_campaign() {
    use airstrike_model::{Action, Campaign, SpecMatrix};
    let mut detail = editing();
    let def = &mut detail.definition;
    def.campaigns.push(Campaign {
        key: "smoke".into(),
        cases: vec!["roundtrip".into()],
        ..Default::default()
    });
    // This single row exceeds the serialized preview budget when expanded.
    let mut variant = MatrixVariant::default();
    for n in 0..48 {
        let key = format!("z{n}");
        let value = "x".repeat(1024);
        variant.config.insert(key.clone(), value.clone());
        def.dimensions.push(Dimension {
            key,
            values: vec![value],
            ..Default::default()
        });
    }
    def.actions.push(Action {
        key: "export".into(),
        ..Default::default()
    });
    for n in 0..220 {
        let mut rule = def.behaviors[0].clone();
        rule.key = format!("export-{n}");
        rule.action = "export".into();
        rule.when.clear();
        def.behaviors.push(rule);
    }
    variant
        .cells
        .insert("action:export".into(), CellIntent::Required);
    def.matrices.push(SpecMatrix {
        key: "export".into(),
        dimensions: variant.config.keys().cloned().collect(),
        columns: vec!["action:export".into()],
        variants: vec![variant],
        ..Default::default()
    });
    let broad = compile(&detail, &Default::default()).unwrap();
    assert!(broad.truncated && broad.assignments.is_empty());
    assert!(!broad.obligations.iter().any(|o| o.action == "export"));
    let scope = LaunchScope {
        campaign: "smoke".into(),
        ..Default::default()
    };
    let smoke = compile(&detail, &scope).unwrap();
    assert!(!smoke.truncated);
    assert_eq!(smoke.assignments.len(), 2);
    assert_eq!(count(&smoke, Disposition::Selected), 3);
    assert!(!smoke.warnings.is_empty());
}
