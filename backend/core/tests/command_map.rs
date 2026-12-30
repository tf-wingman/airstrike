use airstrike_core::planner::{compile, compile_with_bindings, expand_step};
use airstrike_model::{Binding, CommandRoute, LaunchScope, TargetDetail, Task};
use serde_json::json;

fn editor() -> TargetDetail {
    serde_json::from_value(json!({"definition":{
        "dimensions":[{"key":"format","values":["pdf","html","text"]}],
        "hosts":[{"key":"desktop","binding":"local","test":true}],
        "actions":[{"key":"export"}],
        "behaviors":[{"key":"saved","action":"export","check":{"value":"0"}}],
        "matrices":[{"key":"formats","dimensions":["format"],"columns":["action:export"],
            "variants":[
                {"config":{"format":"pdf"},"cells":{"action:export":"required"}},
                {"config":{"format":"html"},"cells":{"action:export":"required"}},
                {"config":{"format":"text"},"cells":{"action:export":"off"}}
            ]}],
        "cases":[{"key":"save","steps":[{
            "key":"write","action":"export","behaviors":["saved"],
            "task":{"kind":"command_map","routes":[
                {"when":{"format":["pdf"]},"command":"publish"},
                {"when":{"format":["html"]},"command":"render"}
            ]}
        }]}]
    }}))
    .unwrap()
}

fn routes(detail: &mut TargetDetail) -> &mut Vec<CommandRoute> {
    let Task::CommandMap { routes } = &mut detail.definition.cases[0].steps[0].task else {
        unreachable!()
    };
    routes
}

#[test]
fn one_case_pins_only_the_required_grant_for_each_ticked_variant() {
    let mut detail = editor();
    let grant = Binding {
        key: "local".into(),
        enabled: true,
        commands: vec!["render".into()],
        ..Default::default()
    };
    let plan = compile_with_bindings(&detail, &LaunchScope::default(), &[grant]).unwrap();
    assert_eq!(plan.assignments.len(), 2);
    let step = &plan.definition.cases[0].steps[0];
    routes(&mut detail)[1].command = "changed-later".into();
    for job in &plan.assignments {
        assert_eq!(job.case, "save");
        let expected = match job.config["format"].as_str() {
            "html" => {
                assert_eq!(job.hosts, ["desktop"]);
                "render"
            }
            "pdf" => {
                assert!(job.hosts.is_empty() && job.blocked.contains("publish"));
                "publish"
            }
            _ => panic!("an unticked format reached dispatch"),
        };
        let resolved = expand_step(step, &job.config, &Default::default()).unwrap();
        assert_eq!(
            resolved.task,
            Task::Command {
                command: expected.into()
            }
        );
    }
}

#[test]
fn route_order_never_changes_the_selected_binding_or_plan() {
    let mut detail = editor();
    let scope = LaunchScope::default();
    let plan = compile(&detail, &scope).unwrap();
    routes(&mut detail).reverse();
    assert_eq!(plan.digest, compile(&detail, &scope).unwrap().digest);
    routes(&mut detail)[0].command = "alternative".into();
    assert_ne!(plan.digest, compile(&detail, &scope).unwrap().digest);
}

#[test]
fn selected_variants_need_one_unambiguous_command_even_offline() {
    let mut detail = editor();
    let second = routes(&mut detail).pop().unwrap();
    let scope = LaunchScope::default();
    let err = compile(&detail, &scope).unwrap_err();
    assert!(err.contains("No command route matches this configuration") && err.contains("write"));
    routes(&mut detail).extend([second.clone(), second]);
    for err in [
        compile(&detail, &scope).unwrap_err(),
        compile_with_bindings(&detail, &scope, &[]).unwrap_err(),
    ] {
        assert!(
            err.contains("Multiple command routes match this configuration")
                && err.contains("write")
        );
    }
}

#[test]
fn reject_missing_conditions_unknown_values_and_dynamic_commands_even_on_inactive_routes() {
    for route in [
        json!({"when":{},"command":"publish"}),
        json!({"when":{"format":[]},"command":"publish"}),
        json!({"when":{"format":["wrong"]},"command":"publish"}),
        json!({"when":{"unknown":["pdf"]},"command":"publish"}),
        json!({"when":{"format":["text"]},"command":"publish-{{format}}"}),
    ] {
        let mut detail = editor();
        routes(&mut detail).push(serde_json::from_value(route).unwrap());
        assert!(compile(&detail, &LaunchScope::default()).is_err());
    }
    let mut detail = editor();
    routes(&mut detail).clear();
    assert!(compile(&detail, &LaunchScope::default()).is_err());
}

#[test]
fn decode_only_fixed_bounded_route_shapes() {
    let route = json!({"when":{"format":["pdf"]},"command":"publish"});
    for routes in [
        json!([{"command":"publish"}]),
        json!([{"command":"publish","when":{},"args":["--unsafe"]}]),
        json!(vec![&route; 1025]),
    ] {
        assert!(
            serde_json::from_value::<Task>(json!({"kind":"command_map","routes":routes})).is_err()
        );
    }
}
