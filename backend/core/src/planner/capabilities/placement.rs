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

#[test]
fn grant_revocation_or_an_incompatible_pin_blocks_work_without_hiding_checks() {
    let (detail, mut bindings) = project();
    let mut scope = LaunchScope {
        host: "basic".into(),
        ..Default::default()
    };
    let pinned = compile_with_bindings(&detail, &scope, &bindings).unwrap();
    let job = &pinned.assignments[0];
    assert!(job.hosts.is_empty());
    assert_eq!(job.build_hosts, ["builder"]);
    assert!(job.blocked.contains("basic lacks fixture command 'start'"));
    assert_eq!(job.checks.len(), 1);
    let mut run = execution::create(pinned, "test").unwrap();
    assert!(execution::admit(&mut run, &[]).unwrap().is_none());
    assert_eq!(run.jobs[0].status, airstrike_model::State::Blocked);
    assert!(run.jobs[0].trials[0].attempts.is_empty());

    scope.host = "browser".into();
    let ready = compile_with_bindings(&detail, &scope, &bindings).unwrap();
    let absent = compile_with_bindings(&detail, &scope, &[]).unwrap();
    assert_ne!(ready.digest, absent.digest);
    assert!(absent.assignments[0].blocked.contains("worker grant"));
    assert!(absent.assignments[0].build_hosts.is_empty());
    bindings[2].commands.clear();
    let no_build = compile_with_bindings(&detail, &scope, &bindings).unwrap();
    assert_eq!(no_build.assignments[0].hosts, ["browser"]);
    assert!(
        no_build.assignments[0]
            .blocked
            .contains("build command 'package'")
    );
    bindings.push(bindings[0].clone());
    assert!(compile_with_bindings(&detail, &scope, &bindings).is_err());
}
