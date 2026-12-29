use super::*;
use serde_json::{Value, json};

fn revise(group: &str, prior: Value, replacement: Value, author: AgentRole) {
    let mut current: Definition = serde_json::from_value(json!({(group): [prior]})).unwrap();
    let update = json!({"answer":"Correct", "changes":{(group):[replacement]}}).to_string();
    let remove = json!({"answer":"Remove", "remove":{(group):["draft"]}}).to_string();
    for request in [&update, &remove] {
        assert!(parse(Coordinator, Edit, request, &current).is_ok());
        assert!(parse(author, Edit, request, &current).is_ok());
        for mode in [Run, Iterate, Discover] {
            assert!(parse(Coordinator, mode, request, &current).is_err());
        }
        for role in [Specification, CaseAuthor, ProgramAuthor, Discovery] {
            if role != author {
                assert!(parse(role, Edit, request, &current).is_err());
            }
        }
    }
    let mut encoded = serde_json::to_value(&current).unwrap();
    for protected in [Value::Null, json!("manual"), json!("approved")] {
        encoded[group][0]["origin"] = protected;
        current = serde_json::from_value(encoded.clone()).unwrap();
        for request in [&update, &remove] {
            assert!(parse(Coordinator, Edit, request, &current).is_err());
        }
    }
}

#[test]
fn draft_planning_records_require_an_explicit_edit_by_the_right_role() {
    revise(
        "matrices",
        json!({"key":"draft","origin":"inferred","name":"Save"}),
        json!({"key":"draft","name":"Save changes"}),
        Specification,
    );
    revise(
        "dimensions",
        json!({"key":"draft","origin":"inferred","values":["en"]}),
        json!({"key":"draft","values":["en","de"]}),
        Specification,
    );
    revise(
        "campaigns",
        json!({"key":"draft","origin":"inferred","name":"Quick checks"}),
        json!({"key":"draft","name":"Startup tests"}),
        CaseAuthor,
    );
}

#[test]
fn only_explicit_edits_can_switch_an_existing_target_to_named_coverage() {
    let matrix = json!({
        "key":"editing","name":"Editing","columns":["action:open"],
        "variants":[{"config":{},"cells":{"action:open":"required"}}]
    });
    let change =
        json!({"answer":"Specify the open check.","changes":{"matrices":[matrix]}}).to_string();
    let current: Definition = serde_json::from_value(json!({"actions":[{"key":"open"}]})).unwrap();
    for mode in [Run, Discover, Iterate] {
        assert!(parse(Coordinator, mode, &change, &current).is_err());
    }
    assert!(parse(Discovery, Edit, &change, &current).is_err());
    let named = parse(Coordinator, Edit, &change, &current)
        .unwrap()
        .changes
        .unwrap();
    airstrike_core::validation::validate(&named).unwrap();
    assert_eq!(named.matrices[0].origin, Some(Origin::Inferred));
    let untick = change.replace("required", "off");
    for mode in [Run, Discover, Iterate] {
        assert!(parse(Coordinator, mode, &untick, &named).is_err());
    }
    let patch =
        r#"{"answer":"Leave intact","changes":{"actions":[{"key":"save","source":"docs"}]}}"#;
    assert_eq!(
        parse(Coordinator, Run, patch, &named)
            .unwrap()
            .changes
            .unwrap()
            .matrices,
        named.matrices
    );
    let remove = r#"{"answer":"Remove","remove":{"matrices":["editing"]}}"#;
    assert!(parse(Coordinator, Edit, remove, &named).is_err());
}

#[test]
fn an_agent_cannot_retire_or_restore_a_campaign() {
    let retire = r#"{"answer":"Hide","changes":{"campaigns":[{"key":"draft","retired":true}]}}"#;
    let current = Definition::default();
    assert!(parse(Coordinator, Edit, retire, &current).is_err());
    let current = serde_json::from_value(json!({
        "campaigns":[{"key":"draft","retired":true,"origin":"inferred"}]
    }))
    .unwrap();
    for request in [
        r#"{"answer":"Restore","changes":{"campaigns":[{"key":"draft"}]}}"#,
        r#"{"answer":"Remove","remove":{"campaigns":["draft"]}}"#,
    ] {
        assert!(parse(Coordinator, Edit, request, &current).is_err());
    }
}

#[test]
fn inventory_corrections_keep_hosts_unbound_and_resources_disabled() {
    revise(
        "hosts",
        json!({"key":"draft","origin":"inferred","test":true}),
        json!({"key":"draft","build":true}),
        Coordinator,
    );
    revise(
        "resources",
        json!({"key":"draft","origin":"inferred","capacity":8,"disabled":true}),
        json!({"key":"draft","capacity":12,"disabled":true}),
        Coordinator,
    );
    let current = serde_json::from_value(json!({
        "hosts":[{"key":"runner","origin":"inferred","binding":"local"}],
        "resources":[{"key":"disk","origin":"inferred","capacity":8}]
    }))
    .unwrap();
    for request in [
        r#"{"answer":"Unbind","changes":{"hosts":[{"key":"runner"}]}}"#,
        r#"{"answer":"Disable","changes":{"resources":[{"key":"disk","disabled":true}]}}"#,
        r#"{"answer":"Remove","remove":{"hosts":["runner"]}}"#,
        r#"{"answer":"Remove","remove":{"resources":["disk"]}}"#,
    ] {
        assert!(parse(Coordinator, Edit, request, &current).is_err());
    }
}

#[test]
fn an_inactive_clone_can_be_corrected_without_activating_or_reparenting_it() {
    let draft = json!({"key":"draft","kind":"parser","parent":"result_parser",
        "origin":"inferred","content":"{}"});
    let mut edited = draft.clone();
    edited["name"] = json!("Parse greeting");
    revise("programs", draft.clone(), edited.clone(), ProgramAuthor);

    let current = serde_json::from_value(json!({
        "programs":[draft,{"key":"live","parent":"draft","kind":"parser",
            "active":true,"content":"{}","origin":"inferred"}]
    }))
    .unwrap();
    for (field, value) in [
        ("active", json!(true)),
        ("parent", json!("live")),
        ("kind", json!("recovery")),
    ] {
        let mut bad = edited.clone();
        bad[field] = value;
        let proposal = json!({"answer":"Edit","changes":{"programs":[bad]}});
        assert!(parse(Coordinator, Edit, &proposal.to_string(), &current).is_err());
    }
    assert!(
        parse(
            Coordinator,
            Edit,
            r#"{"answer":"Remove","remove":{"programs":["live"]}}"#,
            &current
        )
        .is_err()
    );
    let next = parse(
        Coordinator,
        Edit,
        r#"{"answer":"Remove","remove":{"programs":["draft"]}}"#,
        &current,
    )
    .unwrap()
    .changes
    .unwrap();
    assert!(crate::validate_edit(airstrike_model::Access::Owner, &current, &next).is_err());
}
