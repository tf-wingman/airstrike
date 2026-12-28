use crate::{
    execution,
    planner::{compile, compile_with_bindings},
};
use airstrike_model::{Binding, LaunchScope, TargetDetail};
use serde_json::json;

fn project() -> (TargetDetail, Vec<Binding>) {
    let detail = serde_json::from_value(json!({"definition":{
        "hosts":[
            {"key":"basic","binding":"a","test":true,"build":true},
            {"key":"browser","binding":"b","test":true},
            {"key":"builder","binding":"c","build":true}
        ],
        "actions":[{"key":"open"}],
        "behaviors":[{"key":"visible","action":"open","check":{"value":"0"}}],
        "cases":[{"key":"home","build":"package","fixture":"start","steps":[
            {"key":"visit","action":"open","behaviors":["visible"],"task":{
                "kind":"browser","url":"https://example.org","steps":[
                    {"op":"goto","url":"/app"},
                    {"op":"goto","url":"https://app.example.org/home"}
                ]
            }}
        ]}]
    }}))
    .unwrap();
    let bindings = serde_json::from_value(json!([
        {"key":"a","enabled":true},
        {"key":"b","enabled":true,"browser":true,"commands":["start"],
          "origins":["HTTPS://EXAMPLE.ORG:443/","https://app.example.org"]},
        {"key":"c","enabled":true,"commands":["package"]}
    ]))
    .unwrap();
    (detail, bindings)
}

#[test]
fn admission_uses_only_granted_build_and_test_hosts() {
    let (detail, mut bindings) = project();
    let scope = LaunchScope::default();
    let offline = compile(&detail, &scope).unwrap();
    assert_eq!(offline.assignments[0].hosts, ["basic", "browser"]);
    let plan = compile_with_bindings(&detail, &scope, &bindings).unwrap();
    assert_eq!(plan.assignments[0].hosts, ["browser"]);
    assert_eq!(plan.assignments[0].build_hosts, ["builder"]);
    assert_ne!(offline.digest, plan.digest);
    bindings.reverse();
    bindings[1].origins.reverse();
    assert_eq!(
        plan,
        compile_with_bindings(&detail, &scope, &bindings).unwrap()
    );
    let mut run = execution::create(plan, "test").unwrap();
    let build = execution::admit(&mut run, &[]).unwrap().unwrap();
    assert_eq!(build.host, "builder");
    assert_eq!(run.jobs[0].host, "browser");
}
