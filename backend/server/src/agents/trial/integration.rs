//! Exercise the provider adapter without running a real model.

use airstrike_core::{evaluator::step_passed, planner};
use airstrike_model::{Definition, ObservationState, Target, TargetDetail, Verdict};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agents::{defaults, integration::Simulator};

fn scenario() -> serde_json::Result<Definition> {
    serde_json::from_value(json!({
        "hosts":[{"key":"test","binding":"local","test":true}],
        "actions":[{"key":"interact"}],
        "agents":defaults(),
        "cases":[{"key":"refund","steps":[{
            "key":"ask","action":"interact","behaviors":["mentions-card","clarity"],
            "task":{
                "kind":"agent","agent":"test_driver","goal":"Ask where a refund goes",
                "rationale":"Vary wording in a sensitive interaction"
            }
        }]}],
        "behaviors":[
            {"key":"mentions-card","action":"interact","check":{
                "field":"stdout","comparison":"contains","value":"original card"
            }},
            {"key":"clarity","action":"interact","check":{
                "field":"grade","judge":"judge","rubric":"Does the question express uncertainty?"
            }}
        ]
    }))
}

#[tokio::test]
async fn the_driver_and_judge_only_receive_their_own_inputs() -> anyhow::Result<()> {
    let simulator = Simulator::new()?;
    let target = Uuid::now_v7();
    let agents = simulator.service(target);
    let detail = TargetDetail {
        target: Target {
            id: target,
            revision: 1,
            ..Default::default()
        },
        definition: scenario()?,
    };
    let plan = planner::compile(&detail, &Default::default()).map_err(anyhow::Error::msg)?;
    let assignment = &plan.assignments[0];
    let step = &plan.definition.cases[0].steps[0];
    let attempt = Uuid::now_v7();
    let cancel = CancellationToken::new();
    simulator.answer("Will it go back to my original card?\nBearer private-value")?;
    let mut obs = agents
        .drive(&plan, assignment, step, attempt, cancel.clone())
        .await;
    assert_eq!(obs.state, ObservationState::Completed);
    assert!(!obs.stdout.contains("private-value"));
    assert!(!obs.message.contains("fixture-thread"));
    assert!(!step_passed(&plan, assignment, step, &obs));

    simulator
        .answer(r#"{"verdict":"pass","citations":["/stdout"],"reason":"Asks for confirmation"}"#)?;
    obs.grades = agents
        .judge(&plan, assignment, step, &obs, attempt, cancel.clone())
        .await;
    assert_eq!(obs.grades.len(), 1);
    assert_eq!(obs.grades[0].verdict, Verdict::Pass);
    assert!(obs.grades[0].provisional);
    assert!(step_passed(&plan, assignment, step, &obs));
    assert_eq!(
        agents
            .judge(&plan, assignment, step, &obs, attempt, cancel)
            .await,
        obs.grades
    );

    // A replay, and the separate literal check, never requested another turn.
    assert_eq!(simulator.calls("thread/start")?.len(), 2);
    assert!(simulator.calls("thread/resume")?.is_empty());
    let turns = simulator.calls("turn/start")?;
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["input"][0]["text"], "Ask where a refund goes");
    let sample: Value = serde_json::from_str(turns[1]["input"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        sample,
        json!({
            "rubric":"Does the question express uncertainty?",
            "evidence":{"stdout":obs.stdout}
        })
    );
    Ok(())
}
