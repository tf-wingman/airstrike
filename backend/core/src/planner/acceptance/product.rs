use super::*;
use airstrike_model::{CellIntent, ConfigurationSlice, Coverage, Dimension, Labels, ProductIntent};
use serde_json::json;

fn product() -> TargetDetail {
    let mut detail = documents();
    detail.definition.matrices = serde_json::from_value(json!([{
        "key":"documents","dimensions":["role","platform"],"columns":["action:save","action:reopen"],
        "product":{"default":"required","columns":{"action:reopen":{"intent":"off"}},
            "overrides":[
                {"config":{"platform":"linux","role":"viewer"},"cells":{
                    "action:save":{"expected":{"text":"Keep the original document","behaviors":["deny"]}},
                    "action:reopen":{"intent":"required"}
                }},
                {"config":{"platform":"macos","role":"editor"},"cells":{"action:save":{"intent":"off"}}}
            ]
        }
    }])).unwrap();
    detail
}

#[test]
fn named_defaults_exceptions_and_checks_survive_frozen_plans() {
    let mut detail = product();
    let plan = compile(&detail, &Default::default()).unwrap();
    assert_eq!(plan.definition, detail.definition);
    assert!(plan.definition.matrices[0].variants.is_empty());
    assert_eq!(plan.assignments.len(), 3);
    assert_eq!(count(&plan, Disposition::Selected), 4);
    assert_eq!(plan.assignments[1].checks.len(), 2);
    let expected = plan
        .obligations
        .iter()
        .find(|o| o.expected.is_some())
        .unwrap();
    assert_eq!(
        (&expected.behavior[..], &expected.config["role"][..]),
        ("deny", "viewer")
    );
    detail.definition.matrices[0].columns.reverse();
    detail.definition.matrices[0].dimensions.reverse();
    assert_eq!(
        compile(&detail, &Default::default()).unwrap().digest,
        plan.digest
    );
    let p = detail.definition.matrices[0].product.as_mut().unwrap();
    let expectation = p
        .overrides
        .get_mut(&expected.config)
        .unwrap()
        .get_mut("action:save")
        .unwrap()
        .expected
        .as_mut()
        .unwrap();
    expectation.text = "Refuse editing".into();
    let updated = compile(&detail, &Default::default()).unwrap();
    let changed = updated
        .obligations
        .iter()
        .find(|o| o.key == expected.key)
        .unwrap();
    assert_ne!(expected.digest, changed.digest);
    assert_eq!(updated.assignments[0], plan.assignments[0]);
    assert_ne!(
        updated.assignments[1].checks[0].digest,
        plan.assignments[1].checks[0].digest
    );
    let mut scope = LaunchScope {
        policy: Some(Coverage::Pairwise),
        ..Default::default()
    };
    assert_eq!(
        count(&compile(&detail, &scope).unwrap(), Disposition::Selected),
        4
    );
    scope.policy = Some(Coverage::Boundary);
    assert_eq!(
        count(&compile(&detail, &scope).unwrap(), Disposition::Selected),
        4
    );
}

#[test]
fn prose_without_a_mapping_cannot_silently_run_the_old_check() {
    let mut detail = product();
    let config = Labels::from([
        ("platform".into(), "linux".into()),
        ("role".into(), "editor".into()),
    ]);
    detail.definition.matrices[0]
        .product
        .as_mut()
        .unwrap()
        .set_cell(
            &config,
            "action:save",
            serde_json::from_value(json!({"expected":{"text":"Reject overwrites"}})).unwrap(),
        );
    let plan = compile(&detail, &Default::default()).unwrap();
    let gap = plan
        .obligations
        .iter()
        .find(|o| o.config == config)
        .unwrap();
    assert_eq!(gap.disposition, Disposition::Unspecified);
    assert_eq!(gap.expected.as_deref(), Some("Reject overwrites"));
    assert!(gap.checks.is_empty() && gap.reason.contains("assertion"));
    assert!(plan.assignments.iter().all(|a| a.config != config));
}

#[test]
fn mixed_sources_merge_in_slice_order_but_disagreeing_expectations_fail_closed() {
    let mut detail = product();
    let m = &mut detail.definition.matrices[0];
    m.profiles = serde_json::from_value(
        json!([{"when":{"platform":["linux"]}},{"when":{"role":["editor"]}}]),
    )
    .unwrap();
    let extra = serde_json::from_value(json!({
        "key":"explicit","columns":["action:save"],"dimensions":["platform","role"],"variants":[
            {"config":{"platform":"linux","role":"editor"},"cells":{"action:save":"required"}},
            {"config":{"platform":"macos","role":"viewer"},"cells":{"action:save":"required"}}
        ]
    }))
    .unwrap();
    detail.definition.matrices.push(extra);
    let scope = LaunchScope {
        slice: Some(ConfigurationSlice { number: 2, rows: 2 }),
        ..Default::default()
    };
    let plan = compile(&detail, &scope).unwrap();
    assert_eq!(plan.configuration_range.unwrap().total, 4);
    assert_eq!(plan.obligations.len(), 1);
    assert_eq!(plan.assignments[0].config["platform"], "macos");
    let full = compile(&detail, &Default::default()).unwrap();
    assert_eq!(full.obligations.len(), 4);
    detail.definition.matrices[1].variants[0]
        .config
        .insert("role".into(), "viewer".into());
    assert!(
        compile(&detail, &Default::default())
            .unwrap_err()
            .contains("Conflicting expectations")
    );
    let isolated = compile(
        &detail,
        &LaunchScope {
            matrix: Some("documents".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(isolated.obligations.len(), 3);
}

#[test]
fn a_million_rows_stay_compact_and_do_not_launch_a_prefix() {
    let mut detail = documents();
    detail.definition.dimensions = (0..6)
        .map(|i| Dimension {
            key: format!("d{i}"),
            values: (0..10).map(|x| x.to_string()).collect(),
            ..Default::default()
        })
        .collect();
    detail.definition.campaigns.clear();
    detail.definition.behaviors.truncate(1);
    detail.definition.behaviors[0].when.clear();
    let steps = &mut detail.definition.cases[0].steps;
    steps.truncate(1);
    steps[0].behaviors = vec!["accept".into()];
    steps[0].task = airstrike_model::Task::Echo {
        delay_ms: 0,
        text: "result".into(),
    };
    detail.definition.matrices = serde_json::from_value(json!([{
        "key":"large","dimensions":["d0","d1","d2","d3","d4","d5"],"columns":["action:save"],
        "product":{"default":"required"}
    }]))
    .unwrap();
    let all = compile(&detail, &Default::default()).unwrap();
    assert!(all.truncated && all.assignments.is_empty());
    assert!(all.obligations.len() <= 128);
    let scope = LaunchScope {
        slice: Some(ConfigurationSlice {
            number: 1_000_000,
            rows: 1,
        }),
        ..Default::default()
    };
    let last = compile(&detail, &scope).unwrap();
    assert_eq!(last.configuration_range.unwrap().total, 1_000_000);
    let config = last.assignments[0].config.clone();
    assert!(config.values().all(|v| v == "9"));
    assert!(serde_json::to_vec(&last.definition).unwrap().len() < 4096);
    let p = detail.definition.matrices[0].product.as_mut().unwrap();
    p.default = ProductIntent::Off;
    p.set_intent(&config, "action:save", Some(CellIntent::Required));
    let sparse = compile(&detail, &Default::default()).unwrap();
    assert!(!sparse.truncated);
    assert_eq!(sparse.assignments, last.assignments);
    assert_eq!(sparse.obligations.len(), 1);
    let scope = LaunchScope {
        when: [("d0".into(), vec!["8".into()])].into(),
        slice: Some(ConfigurationSlice { number: 1, rows: 5 }),
        ..Default::default()
    };
    let empty = compile(&detail, &scope).unwrap();
    assert_eq!(empty.configuration_range.unwrap().total, 100_000);
    assert!(empty.obligations.is_empty());
}
