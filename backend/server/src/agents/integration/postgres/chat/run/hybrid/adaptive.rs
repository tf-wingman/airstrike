//! The Driver supplies a question, the product answers, then the Judge
//! evaluates only the product response. Replay must contact none of them.

use super::*;
use airstrike_model::{Action, LaunchScope};
use axum::{Json, routing::post};
use serde_json::Value;
use tokio::sync::mpsc;

const GOAL: &str = "Ask for help finding a saved document, varying the user's phrasing.";
const QUESTION: &str =
    "Find my \"Q4\" document {{step:missing.stdout}}\n\", \"extra\": \"still text\\file";
const BODY: &str = r#"{"question":"{{step:ideate.stdout}}","locale":"en"}"#;

async fn prepare(chat: &Chat, url: &str) -> anyhow::Result<Run> {
    support_matrix(chat).await?;
    let mut detail = chat.scope.detail().await?;
    detail.definition.actions.push(Action {
        key: "compose".into(),
        name: "Compose a question".into(),
        ..Default::default()
    });
    detail.definition.cases = serde_json::from_value(json!([{
        "key":"dialogue", "name":"Support dialogue",
        "steps":[
            {
                "key":"ideate","action":"compose",
                "task":{"kind":"agent","agent":AgentRole::TestDriver.to_string(),
                        "goal":GOAL,"rationale":"Exercise varied natural language."}
            },
            {
                "key":"ask","action":"respond","requires":["ideate"],
                "behaviors":["responded","helpful"],
                "task":{"kind":"http","method":"POST","url":url,"body":BODY}
            }
        ]
    }]))?;
    let edit = SaveDefinition {
        revision: detail.target.revision,
        definition: detail.definition,
        reason: "Exercise one varied support question".into(),
    };
    let save = Command::new("definition", Uuid::now_v7(), &edit)?;
    let detail = chat.scope.save_definition(&save, &edit).await?;
    let run = crate::prepare_run(&detail, &LaunchScope::default(), None, "Operator")?;
    let key = Command::new("run", Uuid::now_v7(), &run.plan.digest)?;
    Ok(chat.scope.create_run(&key, run.plan.revision, &run).await?)
}

fn mock_assistant(chat: Arc<Chat>, requests: mpsc::UnboundedSender<Value>) -> Router {
    Router::new().route(
        "/ask",
        post(move |Json(input): Json<Value>| async move {
            requests.send(input).unwrap();
            // Only after consuming the Driver's output may a Judge receive evidence.
            let grade = json!({
                "verdict":"pass", "reason":"A concrete way to locate the document.",
                "citations":["/data/advice"]
            });
            chat.simulator.answer(&grade.to_string()).unwrap();
            Json(json!({"advice": ADVICE}))
        }),
    )
}

struct Dialogue {
    chat: Arc<Chat>,
    run: Run,
    requests: Vec<Value>,
}

async fn dialogue(question: &str) -> anyhow::Result<Option<Dialogue>> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(None);
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    let initial = prepare(&chat, &format!("{origin}/ask")).await?;
    let chat = Arc::new(chat);
    let (requests, mut received) = mpsc::unbounded_channel();
    let app = mock_assistant(chat.clone(), requests);
    chat.simulator.answer(question)?;
    chat.dispatcher.spawn(chat.scope.clone());
    let run = chat.serve_until_finished(initial.id, listener, app).await?;
    chat.dispatcher.shutdown().await;
    chat.service.shutdown().await;
    assert_eq!(run.plan, initial.plan);
    assert_eq!(run.jobs.len(), 1);
    let requests = std::iter::from_fn(|| received.try_recv().ok()).collect();
    Ok(Some(Dialogue {
        chat,
        run,
        requests,
    }))
}

#[tokio::test]
async fn a_masked_driver_response_blocks_the_http_request_and_judge() -> anyhow::Result<()> {
    let Some(Dialogue {
        chat,
        run,
        requests,
    }) = dialogue("Bearer private-fixture").await?
    else {
        return Ok(());
    };
    assert!(requests.is_empty());
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert!(!serde_json::to_string(&run)?.contains("private-fixture"));
    let steps = &run.jobs[0].trials[0].attempts[0].observations;
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[1].state, airstrike_model::ObservationState::Blocked);
    assert!(steps[1].grades.is_empty());
    assert_eq!(run.assessment.counts.blocked, 2);
    Ok(())
}

#[tokio::test]
async fn driver_text_is_one_json_value_and_only_product_output_is_graded() -> anyhow::Result<()> {
    let Some(Dialogue {
        chat,
        run,
        requests,
    }) = dialogue(QUESTION).await?
    else {
        return Ok(());
    };
    assert_eq!(run.status, State::Finished);
    let trial = &run.jobs[0].trials[0];
    assert_eq!(trial.attempts.len(), 1);
    let steps = &trial.attempts[0].observations;
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[0].stdout, QUESTION);
    assert!(steps[0].grades.is_empty());
    assert_eq!(steps[1].http_status, Some(200), "{steps:?}");
    assert_eq!(steps[1].data["advice"], ADVICE);
    assert_eq!(steps[1].grades.len(), 1);
    assert_eq!(steps[1].grades[0].verdict, Verdict::Pass);
    assert_eq!(steps[1].grades[0].citations, ["/data/advice"]);
    let replay = airstrike_core::evaluator::replay(&run).map_err(anyhow::Error::msg)?;
    assert_eq!(replay.checks.len(), 2);
    assert!(
        replay
            .checks
            .iter()
            .all(|check| check.verdict == Verdict::Pass)
    );
    assert_eq!(requests, [json!({"question":QUESTION,"locale":"en"})]);

    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 2);
    assert_ne!(calls[0]["threadId"], calls[1]["threadId"]);
    assert_eq!(calls[0]["input"][0]["text"], GOAL);
    let threads = chat.simulator.calls("thread/start")?;
    assert!(!threads[0].to_string().contains(RUBRIC));
    assert!(!threads[0].to_string().contains(ADVICE));
    let judge: Value = serde_json::from_str(calls[1]["input"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        judge,
        json!({
            "rubric":RUBRIC,
            "evidence":{"data":{"advice":ADVICE},"stdout":steps[1].stdout}
        })
    );
    assert!(chat.scope.messages(None).await?.is_empty());
    Ok(())
}
