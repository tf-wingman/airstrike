use super::*;
use AgentRole::*;
use Mode::*;
use airstrike_model::Action;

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
