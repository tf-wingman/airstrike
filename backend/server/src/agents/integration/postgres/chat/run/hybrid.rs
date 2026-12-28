//! A synthetic help assistant presents one protocol check and one judgment.

use super::*;
use airstrike_model::{AgentRole, Origin};
use axum::{Router, routing::get};
use serde_json::json;
use tokio::net::TcpListener;

const RUBRIC: &str = "Give the user one actionable next step for finding a saved document.";
const ADVICE: &str = "Open Recent documents and select the document you saved.";

async fn support_matrix(chat: &Chat) -> anyhow::Result<()> {
    let mut detail = chat.scope.detail().await?;
    detail.definition.actions = serde_json::from_value(json!([
        {"key":"respond","name":"Answer a support question"}
    ]))?;
    detail.definition.behaviors = serde_json::from_value(json!([
        {
            "key":"responded","action":"respond","name":"The assistant replies",
            "check":{"field":"http_status","comparison":"equals","value":"200"}
        },
        {
            "key":"helpful","action":"respond","name":"The advice is useful",
            "check":{"field":"grade","comparison":"equals","value":"pass",
                     "judge":"judge","rubric":RUBRIC}
        }
    ]))?;
    let edit = SaveDefinition {
        revision: detail.target.revision,
        definition: detail.definition,
        reason: "Describe the two outcomes of answering a question".into(),
    };
    chat.scope
        .save_definition(&Command::new("definition", Uuid::now_v7(), &edit)?, &edit)
        .await?;
    Ok(())
}

async fn author_case(chat: &Chat, origin: &str) -> anyhow::Result<()> {
    let proposal = json!({
        "answer":"Added the support response case.",
        "changes":{"cases":[{
            "key":"support","name":"Find a saved document","source":"User brief",
            "steps":[{
                "key":"ask","action":"respond","behaviors":["responded","helpful"],
                "task":{"kind":"http","url":format!("{origin}/help"),"method":"GET"}
            }]
        }]}
    });
    chat.simulator.answer(&proposal.to_string())?;
    let request = SendMessage {
        agent: AgentRole::CaseAuthor.to_string(),
        content: "/edit Check both outcomes for a GET request to the help endpoint".into(),
    };
    let command = Command::new("messages", Uuid::now_v7(), &request)?;
    let turn = chat
        .service
        .send(
            chat.scope.clone(),
            &command,
            request,
            chat.dispatcher.clone(),
        )
        .await?;
    let sent = chat.settled(turn.id).await?;
    assert_eq!(sent.status, MessageStatus::Completed, "{}", sent.error);
    let saved = chat.scope.detail().await?;
    assert_eq!(saved.target.revision, 4);
    assert_eq!(saved.definition.cases.len(), 1);
    assert_eq!(saved.definition.cases[0].origin, Origin::Inferred);
    assert_eq!(saved.definition.behaviors[1].origin, Origin::Manual);
    assert!(chat.scope.runs().await?.is_empty());
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0]["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains(origin)
    );
    Ok(())
}

async fn run_support(chat: &Chat, listener: TcpListener) -> anyhow::Result<Run> {
    let launch = json!({"answer":"Run support.", "launch":{"cases":["support"]}});
    chat.simulator.answer(&launch.to_string())?;
    let key = Uuid::now_v7();
    let question = "/run Check the support answer";
    let request = chat.send(key, question).await?;
    let sent = chat.settled(request.id).await?;
    assert_eq!(sent.status, MessageStatus::Completed, "{}", sent.error);
    let runs = chat.scope.runs().await?;
    assert_eq!(runs.len(), 1);

    // Start serving only after preparing the Judge reply. The worker cannot
    // ask for a grade until it has received this HTTP response.
    let decision = json!({
        "verdict":"pass","reason":"Identifies where to find the document.",
        "citations":["/stdout"]
    });
    chat.simulator.answer(&decision.to_string())?;
    let app = Router::new().route("/help", get(|| async { ADVICE }));
    let run = tokio::select! {
        result = axum::serve(listener, app) => anyhow::bail!("Fixture server stopped: {result:?}"),
        result = chat.finished(runs[0].id) => result?,
    };
    assert_eq!(chat.send(key, question).await?, request);
    chat.dispatcher.shutdown().await;
    chat.service.shutdown().await;
    assert_eq!(chat.scope.runs().await?.len(), 1);
    assert_eq!(chat.scope.messages(None).await?.len(), 4);
    Ok(run)
}

#[tokio::test]
async fn authored_http_case_uses_one_judge_only_for_the_semantic_check() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    support_matrix(&chat).await?;
    author_case(&chat, &origin).await?;
    let run = run_support(&chat, listener).await?;
    assert_eq!(run.status, State::Finished);
    assert_eq!(run.plan.revision, 4);
    assert_eq!(run.jobs.len(), 1);
    let trial = &run.jobs[0].trials[0];
    assert_eq!(trial.attempts.len(), 1);
    let attempt = &trial.attempts[0];
    let response = &attempt.observations[0];
    assert_eq!(response.http_status, Some(200));
    assert_eq!(response.stdout, ADVICE);
    assert_eq!(response.grades.len(), 1);
    let grade = &response.grades[0];
    assert_eq!(grade.behavior, "helpful");
    assert_eq!(grade.agent, "judge");
    assert_eq!(grade.verdict, Verdict::Pass, "{}", grade.reason);
    assert_eq!(grade.citations, ["/stdout"]);
    assert!(grade.provisional);

    let replay = airstrike_core::evaluator::replay(&run).map_err(anyhow::Error::msg)?;
    assert_eq!(replay.checks.len(), 2);
    for behavior in ["responded", "helpful"] {
        let check = replay
            .checks
            .iter()
            .find(|c| c.behavior == behavior)
            .unwrap();
        assert_eq!(check.trial_id, trial.id);
        assert_eq!(check.attempt_id, Some(attempt.id));
        assert_eq!(check.verdict, Verdict::Pass, "{}", check.reason);
        assert_eq!(check.provisional, behavior == "helpful");
    }
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 3); // Case Author, Coordinator and Judge.
    assert_eq!(chat.simulator.calls("thread/start")?.len(), 3);
    let prompt: serde_json::Value =
        serde_json::from_str(calls[2]["input"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        prompt,
        json!({"rubric": RUBRIC, "evidence": {"stdout": ADVICE}})
    );
    Ok(())
}
