use super::*;
use AgentRole::*;
use Mode::*;
use airstrike_model::Action;

mod drafts;

#[test]
fn read_only_turns_never_parse_commands() {
    let message = r#"{"answer":"Done","launch":{}}"#;
    for mode in [Chat, Review] {
        let result = parse(Coordinator, mode, message, &Definition::default()).unwrap();
        assert_eq!(result.answer, message);
        assert!(result.changes.is_none() && result.launch.is_none());
    }
    for mode in [Discover, Edit] {
        assert!(parse(Coordinator, mode, message, &Definition::default()).is_err());
    }
    let result = parse(Coordinator, Run, message, &Definition::default()).unwrap();
    assert!(result.launch.is_some() && result.changes.is_none());
}

#[test]
fn iterations_need_a_scoped_launch_before_any_edit() {
    let empty = Definition::default();
    for proposal in [
        r#"{"answer":"All","launch":{}}"#,
        r#"{"answer":"Host","launch":{"host":"test"}}"#,
        r#"{"answer":"No run","changes":{"actions":[{"key":"open","source":"user"}]}}"#,
    ] {
        assert!(parse(Coordinator, Iterate, proposal, &empty).is_err());
        assert!(parse(Coordinator, Run, proposal, &empty).is_ok());
    }
    for proposal in [
        r#"{"answer":"No change"}"#,
        r#"{"answer":"One","launch":{"cases":["ready"]}}"#,
        r#"{"answer":"Suite","launch":{"campaign":"smoke"}}"#,
    ] {
        assert!(parse(Coordinator, Iterate, proposal, &empty).is_ok());
    }
}

#[test]
fn malformed_run_selectors_cannot_default_to_the_whole_target() {
    for reply in [
        r#"{"answer":"Run","launch":[]}"#,
        r#"{"answer":"Run","launch":{"case":"specific"}}"#,
        r#"{"answer":"Run","launch":{"host":"first","host":""}}"#,
        r#"["Run",{},{},{}]"#,
    ] {
        assert!(
            parse(Coordinator, Run, reply, &Definition::default()).is_err(),
            "{reply}"
        );
    }
}

#[test]
fn edit_replies_are_strict_and_do_not_echo_bad_input() {
    for reply in [
        r#"{"answer":"ready","privilege":"secret"}"#,
        r#"{"answer":"ready","answer":"secret"}"#,
        r#"{"answer":"ready","changes":{"agents":[{"key":"secret"}]}}"#,
        r#"{"answer":"ready","changes":{"hosts":[{"binding":"secret"}]}}"#,
        r#"{"answer":"ready","changes":{"actions":[{"key":"secret","origin":"approved","source":"user"}]}}"#,
        r#"{"answer":"ready","changes":{"cases":[{"key":"secret"}]}}"#,
    ] {
        let error = parse(Coordinator, Edit, reply, &Definition::default())
            .err()
            .unwrap();
        assert!(!error.contains("secret"));
    }
}

#[test]
fn automatic_cases_cannot_pass_by_repeating_the_expected_text() {
    let proposal = serde_json::json!({
        "answer":"Check the greeting.",
        "changes":{"cases":[{"key":"smoke","source":"user","steps":[{
            "key":"test","action":"greet","behaviors":["greeting"],
            "task":{"kind":"echo","text":"Hello"}
        }]}]}
    })
    .to_string();
    for (role, mode) in [
        (CaseAuthor, Edit),
        (Coordinator, Discover),
        (Coordinator, Run),
    ] {
        let result = parse(role, mode, &proposal, &Definition::default());
        assert!(result.err().unwrap().contains("Echo"));
    }
}

#[test]
fn an_inference_cannot_override_user_decisions() {
    let add =
        r#"{"answer":"From documentation","changes":{"actions":[{"key":"open","source":"docs"}]}}"#;
    let remove = r#"{"answer":"Redundant","remove":{"actions":["open"]}}"#;
    let mut current = Definition::default();
    let changed = parse(Coordinator, Discover, add, &current)
        .unwrap()
        .changes
        .unwrap();
    assert!(current.actions.is_empty());
    assert_eq!(changed.actions[0].origin, Origin::Inferred);
    assert!(parse(Coordinator, Discover, add, &changed).is_err());
    assert!(parse(CaseAuthor, Edit, remove, &changed).is_err());
    assert!(parse(Coordinator, Run, remove, &changed).is_err());
    assert_eq!(
        parse(Specification, Edit, remove, &changed)
            .unwrap()
            .changes,
        Some(current.clone())
    );
    for origin in [Origin::Manual, Origin::Approved] {
        current.actions = vec![Action {
            key: "open".into(),
            origin,
            ..Default::default()
        }];
        for request in [add, remove] {
            assert!(parse(Coordinator, Edit, request, &current).is_err());
        }
    }
}

#[test]
fn discovery_adds_requirements_without_enrolling_hosts_or_provisioning_capacity() {
    let mut current = Definition::default();
    current.hosts.push(airstrike_model::Host {
        key: "runner".into(),
        binding: "local".into(),
        test: true,
        ..Default::default()
    });
    let reply = r#"{"answer":"Need a second system","changes":{
        "hosts":[{"key":"builder","build":true,"notes":"From CI"}],
        "resources":[{"key":"disk","capacity":10,"disabled":true,"hosts":["builder"]}]
    }}"#;
    let next = parse(Discovery, Discover, reply, &current)
        .unwrap()
        .changes
        .unwrap();
    airstrike_core::validation::validate(&next).unwrap();
    assert_eq!(next.hosts[0], current.hosts[0]);
    assert_eq!(next.hosts[0].origin, None);
    assert_eq!(next.hosts[1].origin, Some(Origin::Inferred));
    assert_eq!(next.resources[0].origin, Some(Origin::Inferred));
    assert!(next.hosts[1].binding.is_empty());
    assert!(next.resources[0].disabled);
    for invalid in [
        reply.replace("builder", "runner"),
        reply.replace("\"disabled\":true", "\"disabled\":false"),
        reply.replace("\"build\":true", "\"build\":true,\"binding\":\"remote\""),
    ] {
        assert!(parse(Coordinator, Edit, &invalid, &current).is_err());
    }
}

#[test]
fn proposal_attribution_covers_all_drafts_and_refuses_impersonation() {
    let mut message = serde_json::json!({
        "answer": "Add a draft",
        "changes":{
            "hosts":[{"key":"test","test":true}],
            "resources":[{"key":"disk","capacity":1,"disabled":true}],
            "dimensions":[{"key":"profile","values":["reader"]}],
            "matrices":[{"key":"reading","dimensions":["profile"]}],
            "campaigns":[{"key":"smoke","origin":"inferred"}],
            "programs":[{"key":"draft","kind":"parser","parent":"result_parser","content":"{}"}]
        }
    });
    let current = Definition::default();
    let apply =
        |message: &serde_json::Value| parse(Coordinator, Edit, &message.to_string(), &current);
    let next = apply(&message).unwrap().changes.unwrap();
    assert_eq!(next.dimensions[0].origin, Some(Origin::Inferred));
    assert_eq!(next.matrices[0].origin, Some(Origin::Inferred));
    assert_eq!(next.campaigns[0].origin, Some(Origin::Inferred));
    assert_eq!(next.programs[0].origin, Some(Origin::Inferred));
    for group in [
        "hosts",
        "resources",
        "dimensions",
        "matrices",
        "campaigns",
        "programs",
    ] {
        for fake in ["approved", "manual"] {
            message["changes"][group][0]["origin"] = serde_json::json!(fake);
            assert!(apply(&message).is_err(), "{group}: {fake}");
        }
        message["changes"][group][0]["origin"] = serde_json::json!("inferred");
    }
}

#[test]
fn active_programs_require_a_new_target_clone() {
    let proposal = |key: &str, parent: &str, kind: &str| {
        serde_json::json!({
            "answer": "Clone the default",
            "changes": {
                "programs": [{
                    "key": key, "parent": parent, "kind": kind, "content": "{}", "active": true
                }]
            }
        })
        .to_string()
    };
    let base = Definition::default();
    let first = proposal("parse-json", "result_parser", "parser");
    let next = parse(ProgramAuthor, Edit, &first, &base)
        .unwrap()
        .changes
        .unwrap();
    airstrike_core::programs::validate_programs(&next).unwrap();
    assert!(parse(ProgramAuthor, Edit, &first, &next).is_err());
    let second = proposal("experiment", "parse-json", "parser");
    let latest = parse(ProgramAuthor, Edit, &second, &next)
        .unwrap()
        .changes
        .unwrap();
    assert_eq!(latest.programs[0], next.programs[0]);
    airstrike_core::programs::validate_programs(&latest).unwrap();
    for invalid in [
        proposal("result_parser", "result_parser", "parser"),
        proposal("fake", "test_executor", "parser"),
        proposal("fake", "parse-json", "collector"),
        proposal("auto", "recovery_procedure", "recovery"),
    ] {
        assert!(parse(ProgramAuthor, Edit, &invalid, &next).is_err());
    }
}
