use super::{admit, create, pending, record};
use crate::planner;
use airstrike_model::*;

#[test]
fn scoped_plan_dispatches_no_unrelated_driver_and_keeps_cleanup() {
    let mut target = TargetDetail::default();
    let def = &mut target.definition;
    def.hosts.push(Host {
        key: "host".into(),
        binding: "worker".into(),
        test: true,
        ..Default::default()
    });
    def.actions.push(Action {
        key: "submit".into(),
        ..Default::default()
    });
    def.agents.push(Agent {
        key: "driver".into(),
        role: AgentRole::TestDriver,
        model: "test-model".into(),
        ..Default::default()
    });
    for key in ["adaptive", "exact"] {
        def.behaviors.push(Behavior {
            key: key.into(),
            action: "submit".into(),
            check: Matcher {
                value: "0".into(),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let mut steps = Vec::new();
    for key in ["adaptive", "exact", "cleanup"] {
        let task = if key == "adaptive" {
            Task::Agent {
                agent: "driver".into(),
                goal: "Ask a follow-up".into(),
                rationale: "Adapt to the previous response".into(),
            }
        } else {
            Task::default()
        };
        steps.push(Step {
            key: key.into(),
            action: "submit".into(),
            task,
            behaviors: if key == "cleanup" {
                Vec::new()
            } else {
                vec![key.into()]
            },
            ..Default::default()
        });
    }
    def.cases.push(TestCase {
        key: "path".into(),
        steps,
        ..Default::default()
    });
    let scope = LaunchScope {
        behaviors: vec!["exact".into()],
        ..Default::default()
    };
    let plan = planner::compile(&target, &scope).unwrap();
    let mut run = create(plan, "author").unwrap();
    for expected in ["exact", "cleanup"] {
        let work = admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(work.step.key, expected);
        assert!(matches!(work.step.task, Task::Echo { .. }));
        assert_eq!(
            pending(&run).unwrap().as_slice(),
            std::slice::from_ref(&work)
        );
        record(
            &mut run,
            &work,
            Observation {
                step: expected.into(),
                exit_code: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
    }
    assert_eq!(run.status, State::Finished);
    assert_eq!(run.assessment.verdict, Verdict::Pass);
    assert_eq!(run.assessment.counts.pass, 1);
    assert_eq!(run.jobs[0].trials[0].attempts[0].observations.len(), 2);
}

fn prepared() -> Run {
    let mut plan = super::example(&["check"], 1, 2).plan;
    plan.definition.hosts.push(Host {
        key: "builder".into(),
        binding: "build-worker".into(),
        build: true,
        ..Default::default()
    });
    plan.definition.cases[0].build = "compile".into();
    plan.definition.cases[0].fixture = "reset".into();
    plan.definition.cases[0].steps[0].task = Task::Command {
        command: "verify".into(),
    };
    plan.assignments[0].build_hosts.push("builder".into());
    plan.digest = planner::plan_digest(&plan);
    create(plan, "author").unwrap()
}

#[test]
fn prepare_each_trial_on_the_reserved_builder_and_test_host() {
    let mut run = prepared();
    for trial in 0..2 {
        let mut published = Vec::new();
        for (step, host, output) in [
            ("_build", "builder", Some("build.bin")),
            ("_fixture", "test", Some("fixture.bin")),
            ("check", "test", None),
        ] {
            let work = admit(&mut run, &[]).unwrap().unwrap();
            assert_eq!(work.step.key, step);
            assert_eq!(work.host, host);
            assert_eq!(work.trial_id, run.jobs[0].trials[trial].id);
            assert_eq!(work.attachments, published);
            let restored = serde_json::from_slice(&serde_json::to_vec(&run).unwrap()).unwrap();
            assert_eq!(pending(&restored).unwrap(), std::slice::from_ref(&work));
            let mut receipt = Observation {
                step: step.into(),
                exit_code: Some(0),
                ..Default::default()
            };
            if let Some(name) = output {
                let file = Artifact {
                    id: uuid::Uuid::now_v7(),
                    name: name.into(),
                    media_type: "application/octet-stream".into(),
                    digest: digest(&(name, trial)),
                    bytes: 1,
                };
                published.push(file.clone());
                receipt.files.push(file);
            } else {
                let mut altered = work.clone();
                altered.attachments[0].id = uuid::Uuid::now_v7();
                assert!(record(&mut run, &altered, receipt.clone()).is_err());
            }
            record(&mut run, &work, receipt).unwrap();
        }
        assert_eq!(run.jobs[0].trials[trial].attempts[0].observations.len(), 3);
    }
    assert_eq!(run.status, State::Finished);
}

#[test]
fn preparation_failure_retains_its_receipt_and_blocks_product_dispatch() {
    let mut run = prepared();
    let work = admit(&mut run, &[]).unwrap().unwrap();
    record(
        &mut run,
        &work,
        Observation {
            step: work.step.key.clone(),
            exit_code: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(run.status, State::Blocked);
    assert!(admit(&mut run, &[]).unwrap().is_none());
    let trials = &run.jobs[0].trials;
    assert_eq!(trials[0].attempts[0].observations[0].exit_code, Some(1));
    assert!(trials[1].attempts.is_empty());
}
