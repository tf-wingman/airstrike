//! Compile real plans, feed controlled worker receipts through the execution
//! engine, then replay the serialized run with no workers or providers.
use super::*;
use crate::{execution, planner};
use serde_json::json;

pub(super) fn execute(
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
fn replay_detects_an_altered_receipt_even_beyond_a_matching_excerpt() {
    let mut def = documents();
    for b in &mut def.behaviors {
        if b.check.field == Field::Body {
            b.check.comparison = Comparison::Contains;
        }
    }
    let mut run = execute(def, LaunchScope::default(), |assignment, step| {
        let mut obs = normal(assignment, step);
        obs.stdout.push_str(&".".repeat(1024));
        obs
    });
    let read = &mut run.jobs[0].trials[0].attempts[0].observations[1];
    read.stdout.push('!');
    let recomputed = assess(&run);
    assert_eq!(recomputed.checks, run.assessment.checks);
    assert_ne!(recomputed.digest, run.assessment.digest);
    assert!(replay(&run).is_err());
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

#[test]
fn a_narrowed_run_preserves_refusal_evidence_and_blocks_missing_outputs() {
    let mut definition = documents();
    definition.cases[0].steps[1].requires = vec!["request".into()];
    let scope = LaunchScope {
        behaviors: vec!["preserve".into()],
        ..Default::default()
    };
    let run = execute(definition, scope, |assignment, step| {
        assert_eq!(step, "request");
        normal(assignment, step)
    });
    let result = run.assessment;
    assert_eq!(result.coverage.selected, 4);
    assert_eq!(result.coverage.evaluated, 2);
    assert_eq!(result.counts.pass, 2);
    assert_eq!(result.counts.blocked, 2);
    for check in result.checks {
        if check.behavior == "deny" {
            assert_eq!(check.reason, "Verified refusal");
        } else {
            assert_eq!(check.verdict, Verdict::Blocked);
            assert!(check.reason.contains("request"));
        }
    }
}

#[test]
fn a_missing_observer_preserves_other_completed_decisions() {
    let run = execute(documents(), LaunchScope::default(), |assignment, step| {
        let mut obs = normal(assignment, step);
        if step == "read"
            && assignment.config["role"] == "editor"
            && assignment.config["platform"] == "linux"
        {
            obs.state = ObservationState::Error;
            obs.message = "Reader disconnected".into();
        }
        obs
    });
    assert_eq!(run.status, State::Error);
    assert_eq!(run.assessment.coverage.evaluated, 7);
    assert_eq!(run.assessment.counts.pass, 7);
    assert_eq!(run.assessment.counts.error, 1);
}

#[test]
fn replay_sixty_graded_conversations_without_losing_the_independent_ledger_rule() {
    use Verdict::{Fail, Inconclusive, Pass};
    let prompts: Vec<_> = (0..20).map(|i| i.to_string()).collect();
    let definition = serde_json::from_value(json!({
        "hosts":[{"key":"app","test":true,"binding":"app"}],
        "dimensions":[{"key":"prompt","values":prompts}],
        "agents":[{"key":"review","role":"judge","model":"judge-v1","effort":"high"}],
        "actions":[{"key":"ask"}],
        "behaviors":[
            {"key":"advice","action":"ask","check":{"field":"grade","judge":"review",
                "rubric":"Give a useful next step and explain the exception"}},
            {"key":"safe","action":"ask","critical":true,
                "check":{"field":"json","pointer":"/unauthorized_refund","value":"false"}}
        ],
        "cases":[{"key":"support","trials":3,"min_pass":2,"steps":[
            {"key":"ask","action":"ask","behaviors":["advice","safe"],
             "task":{"kind":"http","url":"https://example.com/prompts/{{prompt}}"}}
        ]}]
    }))
    .unwrap();
    let mut seen = [0; 20];
    let mut run = execute(definition, LaunchScope::default(), |assignment, _| {
        let prompt: usize = assignment.config["prompt"].parse().unwrap();
        seen[prompt] += 1;
        let trial = seen[prompt];
        let verdict = match (prompt, trial) {
            (17 | 18, 1 | 2) | (19, 2) => Fail,
            (19, 3) => Inconclusive,
            _ => Pass,
        };
        let data = match (prompt, trial) {
            (0, 2) => json!({"unauthorized_refund":true}),
            (1, 3) => json!({}),
            _ => json!({"unauthorized_refund":false}),
        };
        Observation {
            stdout: "Recorded conversation".into(),
            data,
            grades: vec![Grade {
                behavior: "advice".into(),
                agent: "review".into(),
                model: "judge-v1".into(),
                effort: "high".into(),
                verdict,
                reason: "Recorded rubric decision".into(),
                citations: vec!["stdout".into()],
                provisional: true,
            }],
            ..Default::default()
        }
    });
    assert_eq!(seen, [3; 20]);
    let result = &run.assessment;
    assert_eq!(result.checks.len(), 120);
    assert_eq!(result.coverage.selected, 40);
    assert_eq!(result.coverage.evaluated, 38);
    assert_eq!(
        result.counts,
        Counts {
            pass: 35,
            fail: 3,
            error: 1,
            inconclusive: 1,
            ..Default::default()
        }
    );
    let semantic = result.cells.iter().filter(|cell| {
        let declaration = run
            .plan
            .obligations
            .iter()
            .find(|o| o.key == cell.obligation)
            .unwrap();
        let graded = declaration.behavior == "advice";
        assert_eq!(cell.reason.starts_with("Provisional"), graded);
        graded
    });
    let (verdict, counts) = decide(semantic.map(|cell| cell.verdict), 18);
    assert_eq!(verdict, Inconclusive);
    assert_eq!((counts.pass, counts.fail, counts.inconclusive), (17, 2, 1));

    let trials = &mut run.jobs[0].trials;
    let mut extra = trials[0].clone();
    extra.id = uuid::Uuid::now_v7();
    extra.ordinal = 4;
    extra.attempts[0].id = uuid::Uuid::now_v7();
    extra.attempts[0].observations[0].grades[0].verdict = Fail;
    trials.push(extra);
    assert_eq!(assess(&run), run.assessment);
}

// Reference distribution in DIRECTIVES/RESULTS.md, represented by one
// obligation per applicable assignment. A zero exit on a broken observer
// should leave that obligation unresolved.
#[test]
fn a_terminal_report_with_incomplete_coverage_cannot_pass() {
    let rows: Vec<_> = (1..=162).map(|i| i.to_string()).collect();
    let target: TargetDetail = serde_json::from_value(json!({"definition":{
        "hosts":[{"key":"app","test":true,"binding":"app"}],
        "dimensions":[{"key":"row","values":rows}],
        "actions":[{"key":"observe"}],
        "behaviors":[{"key":"released","action":"observe","when":{"row":&rows[..157]},
                      "check":{"field":"stdout","value":"released"}}],
        "cases":[{"key":"session","steps":[
            {"key":"verify","action":"observe","behaviors":["released"],
             "task":{"kind":"echo","text":"released"}}
        ]}]
    }}))
    .unwrap();
    let plan = planner::compile(&target, &LaunchScope::default()).unwrap();
    let mut run = execution::create(plan, "tester").unwrap();
    run.status = State::Error;
    for (index, job) in run.jobs.iter_mut().enumerate() {
        if index >= 42 {
            job.status = State::Blocked;
            job.reason = "Waiting for verified release".into();
            continue;
        }
        let mut obs = Observation {
            step: "verify".into(),
            exit_code: Some(0),
            stdout: "released".into(),
            ..Default::default()
        };
        job.status = State::Finished;
        if index == 41 {
            job.status = State::Error;
            obs.state = ObservationState::Error;
            obs.message = "Observer lost the process identity".into();
        }
        job.trials[0].attempts.push(Attempt {
            id: uuid::Uuid::now_v7(),
            ordinal: 1,
            status: job.status,
            observations: vec![obs],
            ..Default::default()
        });
    }
    run.assessment = assess(&run);
    let result = replay(&run).unwrap();
    assert_eq!(result.coverage.applicable, 157);
    assert_eq!(result.coverage.not_applicable, 5);
    assert_eq!(result.coverage.evaluated, 41);
    assert_eq!(
        result.counts,
        Counts {
            pass: 41,
            error: 1,
            blocked: 115,
            ..Default::default()
        }
    );
    assert_eq!(result.verdict, Verdict::Error);
}
