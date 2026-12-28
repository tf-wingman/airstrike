//! Compile real plans, feed controlled worker receipts through the execution
//! engine, then replay the serialized run with no workers or providers.
use super::*;
use crate::{execution, planner};
use serde_json::json;

fn execute(
    definition: Definition,
    scope: LaunchScope,
    mut observe: impl FnMut(&Assignment, &str) -> Observation,
) -> Run {
    let target = TargetDetail {
        definition,
        ..Default::default()
    };
    let plan = planner::compile(&target, &scope).unwrap();
    let mut run = execution::create(plan, "tester").unwrap();
    while let Some(work) = execution::admit(&mut run, &[]).unwrap() {
        let assignment = run
            .plan
            .assignments
            .iter()
            .find(|a| a.key == work.assignment_key)
            .unwrap();
        let mut obs = observe(assignment, &work.step.key);
        obs.step.clone_from(&work.step.key);
        execution::record(&mut run, &work, obs).unwrap();
    }
    assert!(run.status.terminal());
    let saved: Run = serde_json::from_slice(&serde_json::to_vec(&run).unwrap()).unwrap();
    assert_eq!(replay(&saved).unwrap(), run.assessment);
    saved
}

fn documents() -> Definition {
    serde_json::from_value(json!({
        "hosts": [
            {"key":"linux", "platform":"linux","binding":"one", "test":true},
            {"key":"mac", "platform":"mac","binding":"two", "test":true}
        ],
        "dimensions": [
            {"key":"platform","values":["linux","mac"]},
            {"key":"role","values":["viewer","editor"]}
        ],
        "actions": [{"key":"save"},{"key":"reopen"}],
        "behaviors": [
            {"key":"accept","action":"save","when":{"role":["editor"]},
             "check":{"field":"http_status","value":"200"}},
            {"key":"deny","action":"save","when":{"role":["viewer"]},"expectation":"refuse",
             "check":{"field":"http_status","value":"403"}},
            {"key":"preserve","action":"reopen","when":{"role":["viewer"]},
             "check":{"field":"body","value":"original"}},
            {"key":"change","action":"reopen","when":{"role":["editor"]},
             "check":{"field":"body","value":"changed"}}
        ],
        "cases":[{"key":"document", "steps":[
            {"key":"request","action":"save","behaviors":["accept","deny"],
             "task":{"kind":"http","url":"https://example.com/document","method":"PUT"}},
            {"key":"read","action":"reopen","behaviors":["preserve","change"],
             "task":{"kind":"http","url":"https://example.com/document"}}
        ]}]
    }))
    .unwrap()
}

fn normal(assignment: &Assignment, step: &str) -> Observation {
    let viewer = assignment.config["role"] == "viewer";
    Observation {
        http_status: Some(if viewer && step == "request" {
            403
        } else {
            200
        }),
        stdout: if viewer { "original" } else { "changed" }.into(),
        ..Default::default()
    }
}

#[test]
fn a_false_permission_and_changed_bytes_are_independent_failures() {
    for (step, violated) in [("request", "deny"), ("read", "preserve")] {
        let run = execute(
            documents(),
            LaunchScope::default(),
            |assignment, current| {
                let mut obs = normal(assignment, current);
                if current == step
                    && assignment.config["platform"] == "linux"
                    && assignment.config["role"] == "viewer"
                {
                    obs.http_status = Some(200);
                    obs.stdout = "changed".into();
                }
                obs
            },
        );
        let result = run.assessment;
        assert_eq!(result.counts.pass, 7);
        assert_eq!(result.counts.fail, 1);
        assert_eq!(result.coverage.evaluated, 8);
        let failed = result
            .checks
            .iter()
            .find(|r| r.verdict == Verdict::Fail)
            .unwrap();
        assert_eq!(failed.behavior, violated);
    }
}

#[test]
fn a_missing_host_and_a_scoped_launch_have_different_denominators() {
    let mut offline = documents();
    offline.hosts[1].disabled = true;
    let all = execute(offline, LaunchScope::default(), normal).assessment;
    assert_eq!(all.coverage.selected, 8);
    assert_eq!(all.coverage.evaluated, 4);
    assert_eq!(all.counts.blocked, 4);
    assert_eq!(all.verdict, Verdict::Blocked);
    let selected = execute(
        documents(),
        LaunchScope {
            host: "linux".into(),
            ..Default::default()
        },
        normal,
    )
    .assessment;
    assert_eq!(selected.coverage.applicable, 8);
    assert_eq!(selected.coverage.selected, 4);
    assert_eq!(selected.coverage.evaluated, 4);
    assert_eq!(selected.verdict, Verdict::Pass);
}
