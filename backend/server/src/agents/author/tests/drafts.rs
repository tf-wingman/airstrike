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
