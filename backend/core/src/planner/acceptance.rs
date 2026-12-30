use super::{compile, subset};
use airstrike_model::{Disposition, LaunchScope, Plan, TargetDetail};
use std::collections::BTreeSet;

// Two independent platforms, two roles, one parameterized case, two witnesses
// per configuration. The second Linux Host adds capacity only.
fn documents() -> TargetDetail {
    serde_json::from_value(serde_json::json!({
        "target":{"revision":7, "source_revision":"demo-r3"},
        "definition":{
            "dimensions":[
                {"key":"platform","values":["linux","macos"]},
                {"key":"role","values":["editor","viewer"]}
            ],
            "hosts":[
                {"key":"linux-b","binding":"worker-b","platform":"linux","test":true},
                {"key":"linux-a","binding":"worker-a","platform":"linux","test":true},
                {"key":"mac","binding":"worker-c","platform":"macos","test":true}
            ],
            "actions":[{"key":"save"},{"key":"reopen"}],
            "behaviors":[
                {"key":"accept","action":"save","when":{"role":["editor"]},"check":{"field":"http_status","value":"200"}},
                {"key":"deny","action":"save","when":{"role":["viewer"]},"expectation":"refuse","check":{"field":"http_status","value":"403"}},
                {"key":"changed","action":"reopen","when":{"role":["editor"]},"check":{"field":"stdout","value":"new"}},
                {"key":"preserved","action":"reopen","when":{"role":["viewer"]},"check":{"field":"stdout","value":"old"}}
            ],
            "cases":[{"key":"roundtrip","steps":[
                {"key":"decision","action":"save","behaviors":["deny","accept"],"task":{"kind":"http","method":"POST","url":"https://example.org/save/{{role}}"}},
                {"key":"witness","action":"reopen","behaviors":["preserved","changed"],"task":{"kind":"http","url":"https://example.org/read/{{role}}"}}
            ]}],
            "campaigns":[{"key":"viewer","when":{"role":["viewer"]}}]
        }
    })).unwrap()
}

fn count(plan: &Plan, status: Disposition) -> usize {
    plan.obligations
        .iter()
        .filter(|o| o.disposition == status)
        .count()
}

mod named;
mod parity;
mod product;
mod slices;

#[test]
fn pairwise_covers_each_behavior_independently_after_excluding_invalid_rows() {
    use airstrike_model::{Coverage, Dimension, Exclusion};
    let mut detail = documents();
    for key in ["compact", "dark"] {
        detail.definition.dimensions.push(Dimension {
            key: key.into(),
            values: ["off", "on"].map(String::from).into(),
            ..Default::default()
        });
    }
    detail.definition.exclusions.push(Exclusion {
        key: "unsupported".into(),
        reason: "Compact dark mode requires Linux".into(),
        invalid: true,
        when: [("compact", "on"), ("dark", "on"), ("platform", "macos")]
            .map(|(k, v)| (k.into(), vec![v.into()]))
            .into(),
    });
    let scope = LaunchScope {
        policy: Some(Coverage::Pairwise),
        seed: 107,
        ..Default::default()
    };
    let plan = compile(&detail, &scope).unwrap();
    assert_eq!(plan, compile(&detail, &scope).unwrap());
    assert_eq!(count(&plan, Disposition::Invalid), 8);
    assert_eq!(count(&plan, Disposition::Missing), 0);
    assert!(count(&plan, Disposition::Selected) < 28);
    for behavior in &detail.definition.behaviors {
        for (a, b) in [
            ("compact", "dark"),
            ("compact", "platform"),
            ("dark", "platform"),
        ] {
            let pairs: BTreeSet<_> = plan
                .obligations
                .iter()
                .filter(|c| c.behavior == behavior.key && c.disposition == Disposition::Selected)
                .map(|c| (&c.config[a], &c.config[b]))
                .collect();
            assert_eq!(pairs.len(), 4, "{} {a} {b}", behavior.key);
        }
    }
}

#[test]
fn campaign_boundaries_use_authored_order_and_overrides_keep_the_campaign_filter() {
    use airstrike_model::{Coverage, Dimension};
    let mut detail = documents();
    detail.definition.dimensions.push(Dimension {
        key: "length".into(),
        values: ["100", "1", "99"].map(String::from).into(),
        ..Default::default()
    });
    detail.definition.campaigns[0].policy = Coverage::Boundary;
    detail.definition.behaviors[1].critical = true;
    detail.definition.cases[0].tags.push("change".into());
    let mut scope = LaunchScope {
        campaign: "viewer".into(),
        ..Default::default()
    };
    let boundary = compile(&detail, &scope).unwrap();
    assert_eq!(boundary.assignments.len(), 4);
    assert!(
        boundary
            .assignments
            .iter()
            .all(|a| a.config["length"] != "1")
    );
    assert_eq!(count(&boundary, Disposition::Selected), 8);

    scope.policy = Some(Coverage::Risk);
    let risk = compile(&detail, &scope).unwrap();
    assert_eq!(risk.assignments.len(), 6);
    assert_eq!(count(&risk, Disposition::Selected), 6);
    for a in &risk.assignments {
        assert_eq!(a.config["role"], "viewer");
        assert_eq!(a.checks[0].behavior, "deny");
    }
    scope.policy = Some(Coverage::Regression);
    assert!(compile(&detail, &scope).unwrap().assignments.is_empty());
    scope.policy = Some(Coverage::Change);
    let change = compile(&detail, &scope).unwrap();
    assert_eq!(change.assignments.len(), 6);
    assert_eq!(count(&change, Disposition::Selected), 12);
}

#[test]
fn a_narrow_scope_retains_required_state_checks_only_when_declared() {
    let mut detail = documents();
    let scope = LaunchScope {
        behaviors: vec!["changed".into()],
        ..Default::default()
    };
    let independent = compile(&detail, &scope).unwrap();
    assert_eq!(count(&independent, Disposition::Selected), 2);
    assert_eq!(independent.assignments[0].checks[0].step, "witness");
    detail.definition.cases[0].steps[1]
        .requires
        .push("decision".into());
    let dependent = compile(&detail, &scope).unwrap();
    assert_eq!(count(&dependent, Disposition::Selected), 4);
    for job in &dependent.assignments {
        assert_eq!(job.checks[0].behavior, "accept");
        assert_eq!(job.checks[1].behavior, "changed");
        assert!(
            job.reasons
                .iter()
                .any(|reason| reason.contains("dependencies"))
        );
    }
}

#[test]
fn one_case_covers_eight_promises_without_multiplying_interchangeable_hosts() {
    let plan = compile(&documents(), &LaunchScope::default()).unwrap();
    assert_eq!(plan.assignments.len(), 4);
    assert_eq!(count(&plan, Disposition::Selected), 8);
    assert_eq!(count(&plan, Disposition::Missing), 0);
    let mut keys = BTreeSet::new();
    for a in &plan.assignments {
        assert_eq!(a.trials, 1);
        assert_eq!(a.checks.len(), 2);
        assert!(a.blocked.is_empty());
        match a.config["platform"].as_str() {
            "linux" => assert_eq!(a.hosts, ["linux-a", "linux-b"]),
            "macos" => assert_eq!(a.hosts, ["mac"]),
            _ => panic!("unexpected platform"),
        }
        for check in &a.checks {
            assert!(keys.insert(&check.key));
        }
        let rerun = subset(&plan, &a.key).unwrap();
        assert_eq!(rerun.assignments.len(), 1);
        assert_eq!(count(&rerun, Disposition::Selected), 2);
        assert_eq!(count(&rerun, Disposition::Unselected), 6);
    }
}

#[test]
fn a_pinned_host_never_moves_even_when_an_equivalent_is_available() {
    let mut detail = documents();
    let mut scope = LaunchScope {
        campaign: "viewer".into(),
        ..Default::default()
    };
    assert_eq!(compile(&detail, &scope).unwrap().assignments.len(), 2);
    scope.host = "linux-a".into();
    let pinned = compile(&detail, &scope).unwrap();
    assert_eq!(pinned.assignments.len(), 1);
    assert_eq!(pinned.assignments[0].hosts, ["linux-a"]);
    assert_eq!(pinned.assignments[0].config["role"], "viewer");
    detail.definition.hosts[1].disabled = true;
    let unavailable = compile(&detail, &scope).unwrap();
    assert!(unavailable.assignments[0].hosts.is_empty());
    assert!(!unavailable.assignments[0].blocked.is_empty());
    assert_eq!(count(&unavailable, Disposition::Selected), 2);
    assert_eq!(count(&unavailable, Disposition::Unselected), 6);
}

#[test]
fn large_products_require_an_exact_slice_and_never_dispatch_a_prefix() {
    let mut detail = documents();
    let mut scope = LaunchScope::default();
    for index in 0..62 {
        let key = format!("feature{index}");
        detail
            .definition
            .dimensions
            .push(airstrike_model::Dimension {
                key: key.clone(),
                values: vec!["off".into(), "on".into()],
                ..Default::default()
            });
        scope.when.insert(key, vec!["off".into()]);
    }
    let broad = compile(&detail, &LaunchScope::default()).unwrap();
    assert!(broad.truncated);
    assert!(broad.assignments.is_empty());
    assert!(broad.obligations.iter().all(|o| o.checks.is_empty()));
    assert!(crate::execution::create(broad, "tester").is_err());

    let narrow = compile(&detail, &scope).unwrap();
    assert!(!narrow.truncated);
    assert!(!narrow.warnings.is_empty());
    assert_eq!(narrow.assignments.len(), 4);
    assert_eq!(count(&narrow, Disposition::Selected), 8);
}

#[test]
fn wide_labels_can_exceed_the_byte_budget_before_the_row_limit() {
    let mut detail = documents();
    let mut scope = LaunchScope::default();
    for i in 0..8 {
        let key = format!("input{i}");
        let values = vec!["a".repeat(512), "b".repeat(512)];
        scope.when.insert(key.clone(), vec![values[0].clone()]);
        detail
            .definition
            .dimensions
            .push(airstrike_model::Dimension {
                key,
                values,
                ..Default::default()
            });
    }
    let slice = compile(&detail, &scope).unwrap();
    assert!(!slice.truncated);
    assert!(!slice.warnings.is_empty());
    assert_eq!(slice.assignments.len(), 4);
}

#[test]
fn reordered_declarations_keep_identity_and_only_changed_promises_get_new_digests() {
    let mut detail = documents();
    let scope = LaunchScope::default();
    let baseline = compile(&detail, &scope).unwrap();
    detail.definition.hosts.reverse();
    detail.definition.behaviors.reverse();
    detail.definition.dimensions.reverse();
    detail.definition.cases[0].steps[0].behaviors.reverse();
    let reordered = compile(&detail, &scope).unwrap();
    assert_eq!(reordered.definition, detail.definition);
    assert_ne!(reordered.definition, baseline.definition);
    assert_eq!(reordered.digest, baseline.digest);
    assert_eq!(reordered.obligations, baseline.obligations);
    assert_eq!(reordered.assignments, baseline.assignments);

    let refusal = detail
        .definition
        .behaviors
        .iter_mut()
        .find(|b| b.key == "deny")
        .unwrap();
    refusal.check.value = "401".into();
    let changed = compile(&detail, &scope).unwrap();
    assert_ne!(changed.digest, baseline.digest);
    let mut revisions = 0;
    for (before, after) in baseline.assignments.iter().zip(&changed.assignments) {
        assert_eq!(before.key, after.key);
        for (old, new) in before.checks.iter().zip(&after.checks) {
            assert_eq!(old.key, new.key);
            assert_eq!(old.obligation, new.obligation);
            if old.digest != new.digest {
                assert_eq!(new.behavior, "deny");
                revisions += 1;
            }
        }
    }
    assert_eq!(revisions, 2);
}
