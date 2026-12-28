use super::{catalog, collect, parse, render, validate_lineage, validate_programs};
use crate::{evaluator, execution, planner};
use airstrike_model::*;
use serde_json::json;
use uuid::Uuid;

#[test]
fn each_shipped_extension_can_be_cloned_without_changing_the_catalog() {
    let release = catalog();
    for role in release
        .roles
        .iter()
        .filter(|role| role.ownership == "default" || role.kind == "recovery")
    {
        let program = Program {
            key: "local".into(),
            kind: serde_json::from_value(json!(role.kind)).unwrap(),
            parent: role.key.clone(),
            content: role.content.clone(),
            active: true,
            ..Default::default()
        };
        let mut def = Definition {
            programs: vec![program.clone()],
            ..Default::default()
        };
        validate_programs(&def).unwrap();
        def.programs.push(Program {
            key: "second".into(),
            ..program
        });
        assert_eq!(validate_programs(&def).is_ok(), role.kind == "parser");
        def.programs[0].active = false;
        validate_programs(&def).unwrap();
    }
    assert_eq!(release, catalog());
}

#[test]
fn saving_new_extensions_cannot_change_an_accepted_trial_or_its_report() {
    let mut detail: TargetDetail = serde_json::from_value(json!({
        "target":{"id":Uuid::now_v7(), "revision":1},
        "definition":{
            "hosts":[{"key":"test","test":true,"binding":"local"}],
            "actions":[{"key":"read"}],
            "behaviors":[{"key":"status","action":"read","check":{"field":"json","pointer":"/result","value":"ready"}}],
            "cases":[{"key":"startup","steps":[{
                "key":"inspect","action":"read","behaviors":["status"],"parser":"fields",
                "task":{"kind":"echo","text":"result=stopped"}
            }]}],
            "programs":[
                {"key":"fields","kind":"parser","parent":"result_parser","content":r#"{"format":"key_value"}"#,"active":true},
                {"key":"log","kind":"collector","parent":"result_collector","content":r#"{"require":["stdout"]}"#,"active":true},
                {"key":"audit","kind":"renderer","parent":"report_renderer","content":r#"{"title":"Audit {{verdict}}"}"#,"active":true}
            ]
        }
    })).unwrap();
    validate_programs(&detail.definition).unwrap();
    let plan = planner::compile(&detail, &LaunchScope::default()).unwrap();
    let mut run = execution::create(plan, "operator").unwrap();
    let work = execution::admit(&mut run, &[]).unwrap().unwrap();

    detail.target.revision += 1;
    detail.definition.programs[0].content = r#"{"format":"json"}"#.into();
    detail.definition.programs[2].content = r#"{"title":"New report"}"#.into();
    validate_lineage(&run.plan.definition, &detail.definition).unwrap();
    validate_programs(&detail.definition).unwrap();
    let next = planner::compile(&detail, &LaunchScope::default()).unwrap();
    assert_ne!(next.digest, run.plan.digest);

    let Task::Echo { text, .. } = &work.step.task else {
        panic!("expected a deterministic step")
    };
    let mut obs = Observation {
        step: work.step.key.clone(),
        stdout: text.clone(),
        exit_code: Some(0),
        ..Default::default()
    };
    assert!(parse(&next.definition, &work.step, &mut obs).is_err());
    collect(&run.plan.definition, &obs).unwrap();
    parse(&run.plan.definition, &work.step, &mut obs).unwrap();
    execution::record(&mut run, &work, obs).unwrap();
    assert_eq!(run.assessment.verdict, Verdict::Fail);
    assert_eq!(evaluator::assess(&run), run.assessment);
    let export: serde_json::Value = serde_json::from_str(&render(&run, "json").unwrap()).unwrap();
    let parser = &export["extensions"][0];
    assert_eq!(parser["digest"], digest(&run.plan.definition.programs[0]));
    assert_eq!(parser["configured_steps"], json!(["startup/inspect"]));
    assert!(parser.get("content").is_none());
    for format in ["text", "html"] {
        let printed = render(&run, format).unwrap();
        assert!(printed.contains("Audit fail"));
        assert!(printed.contains("stopped"));
        assert!(printed.contains("startup/inspect"));
        assert!(!printed.contains("New report"));
    }
}
