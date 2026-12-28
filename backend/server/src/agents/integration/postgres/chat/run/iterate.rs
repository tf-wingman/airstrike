//! Hold the first product response until the test authorizes completion.
//! The same request key must survive every phase without repeating a turn.

mod limits;
mod restart;
mod stop;

use super::*;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc};

const REQUEST: &str = "/iterate Check the greeting endpoint on the test host";
const PROPOSAL: &str = "I would also check the status code.";

fn improve(first: &Value) -> Value {
    let mut case = first["changes"]["cases"][0].clone();
    case["steps"][0]["behaviors"] = json!(["greeted", "available"]);
    json!({
        "answer":PROPOSAL,
        "changes":{
            "behaviors":[{
                "key":"available", "action":"greet", "name":"HTTP request succeeds",
                "source":"Greeting endpoint contract","origin":"inferred","expectation":"allow",
                "check":{"field":"http_status","comparison":"equals","value":"200"}
            }],
            "cases":[case]
        },
        "launch":first["launch"]
    })
}

struct Cycle {
    chat: Chat,
    settled: Message,
    runs: Vec<Run>,
}

async fn exercise(
    propose: impl FnOnce(&Value) -> Value,
    intervene: impl AsyncFnOnce(&mut Chat) -> anyhow::Result<()>,
) -> anyhow::Result<Option<Cycle>> {
    with_review_control(propose, intervene, async |_, _| Ok(())).await
}

async fn with_review_control(
    propose: impl FnOnce(&Value) -> Value,
    intervene: impl AsyncFnOnce(&mut Chat) -> anyhow::Result<()>,
    after_response: impl AsyncFnOnce(&mut Chat, Uuid) -> anyhow::Result<()>,
) -> anyhow::Result<Option<Cycle>> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(None);
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    let first = greeting_run(&origin);
    chat.simulator.answer(&first.to_string())?;

    let (arrived, mut requests) = mpsc::unbounded_channel();
    let release = Arc::new(Semaphore::new(0));
    let gate = release.clone();
    let app = Router::new().route(
        "/greeting",
        get(move || async move {
            arrived.send(()).unwrap();
            let _permit = gate.acquire().await.unwrap();
            "Hello from the fixture"
        }),
    );

    let work = async move {
        let key = Uuid::now_v7();
        let request = chat.send(key, REQUEST).await?;
        tokio::select! {
            result = requests.recv() => anyhow::ensure!(result.is_some(), "Fixture disconnected"),
            result = chat.settled(request.id) => anyhow::bail!("Settled before first request: {:?}", result?),
        }
        let messages = chat.scope.messages(None).await?;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].id, request.id);
        assert_eq!(messages[0].status, MessageStatus::Running);
        assert_eq!(chat.send(key, REQUEST).await?, request);
        assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
        let runs = chat.scope.runs().await?;
        assert_eq!(runs.len(), 1);
        let original = runs[0].id;
        let waiting = chat
            .scope
            .waiting_iteration(request.id)
            .await?
            .expect("waiting on first run");
        assert_eq!(waiting.run_id, original);
        assert_eq!(waiting.target_revision, 3);
        chat.simulator.answer(&propose(&first).to_string())?;
        timeout(Duration::from_secs(5), intervene(&mut chat)).await??;
        release.add_permits(1);
        after_response(&mut chat, original).await?;

        let settled = chat.settled(request.id).await?;
        let author = chat.store.scope(request.actor, request.target_id);
        let replay = chat.send_as(&author, key, REQUEST).await;
        if chat.scope.actor_id() == request.actor {
            assert_eq!(replay?, request);
        } else {
            assert!(matches!(replay, Err(Error::NotFound | Error::Forbidden)));
        }
        let mut runs = Vec::new();
        for summary in chat.scope.runs().await? {
            let run = chat.finished(summary.id).await?;
            let replay = airstrike_core::evaluator::replay(&run).map_err(anyhow::Error::msg)?;
            assert_eq!(replay.verdict, Verdict::Pass);
            runs.push(run);
        }
        chat.dispatcher.shutdown().await;
        chat.service.shutdown().await;
        assert!(chat.scope.active_messages().await?.is_empty());
        assert!(chat.scope.waiting_iteration(request.id).await?.is_none());
        runs.sort_by_key(|run| run.plan.revision);
        assert_eq!(runs[0].id, original);
        assert_eq!(requests.len() + 1, runs.len());
        Ok(Some(Cycle {
            chat,
            settled,
            runs,
        }))
    };
    tokio::select! {
        result = axum::serve(listener, app) => anyhow::bail!("Fixture server stopped: {result:?}"),
        result = work => result,
    }
}

#[tokio::test]
async fn one_coordinator_thread_adds_one_deterministic_check_then_stops() -> anyhow::Result<()> {
    let Some(cycle) = exercise(improve, async |_| Ok(())).await? else {
        return Ok(());
    };
    let Cycle {
        chat,
        settled,
        runs,
    } = cycle;
    assert_eq!(
        settled.status,
        MessageStatus::Completed,
        "{}",
        settled.error
    );
    assert_eq!(runs.len(), 2);
    let first = &runs[0];
    let child = &runs[1];
    assert_eq!(first.plan.revision, 3);
    assert_eq!(child.plan.revision, 4);
    assert_eq!(child.parent_run_id, Some(first.id));
    assert_eq!(child.plan.scope, first.plan.scope);
    assert_eq!(first.assessment.checks.len(), 1);
    assert_eq!(child.assessment.checks.len(), 2);
    assert_eq!(
        child.plan.definition.behaviors[0],
        first.plan.definition.behaviors[0]
    );
    assert_eq!(child.plan.definition.behaviors[1].key, "available");
    assert_eq!(
        child.plan.definition.behaviors[1].origin,
        airstrike_model::Origin::Inferred
    );
    let step = &child.plan.definition.cases[0].steps[0];
    assert_eq!(step.task, first.plan.definition.cases[0].steps[0].task);
    assert_eq!(step.behaviors, ["greeted", "available"]);

    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["threadId"], calls[1]["threadId"]);
    assert_eq!(chat.simulator.calls("thread/start")?.len(), 1);
    assert_eq!(chat.simulator.calls("thread/resume")?.len(), 1);
    let prompt: Value = serde_json::from_str(calls[1]["input"][0]["text"].as_str().unwrap())?;
    let context = &prompt["untrusted_context"];
    assert_eq!(context["first_run"]["id"], first.id.to_string());
    assert_eq!(context["first_run"]["digest"], first.plan.digest);
    assert_eq!(context["scope"], json!(first.plan.scope));
    let sample = &context["sample"][0];
    assert_eq!(sample["case"]["key"], "greeting");
    assert_eq!(
        sample["observations"][0]["stdout_excerpt"],
        "Hello from the fixture"
    );
    assert_eq!(sample["observations"][0]["http_status"], 200);
    assert!(context.get("history").is_none());
    assert!(context.get("source").is_none());
    let messages = chat.scope.messages(None).await?;
    assert_eq!(messages.len(), 2);
    let receipt = &messages[1];
    assert_eq!(receipt.role, MessageRole::Assistant);
    assert_eq!(receipt.reply_to, Some(settled.id));
    assert!(receipt.content.contains(&first.id.to_string()));
    assert!(receipt.content.contains(&child.id.to_string()));
    assert!(!receipt.content.contains("Run the greeting smoke test."));
    assert!(!receipt.content.contains(PROPOSAL));
    assert!(!receipt.content.contains("Hello from the fixture"));
    Ok(())
}
