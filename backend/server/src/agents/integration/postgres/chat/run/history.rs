use super::*;
use serde_json::Value;

async fn review(chat: &Chat, question: &str) -> anyhow::Result<Value> {
    chat.simulator.answer("Reviewed.")?;
    let request = chat.send(Uuid::now_v7(), question).await?;
    let turn = chat.settled(request.id).await?;
    assert_eq!(turn.status, MessageStatus::Completed, "{}", turn.error);
    let calls = chat.simulator.calls("turn/start")?;
    let last = calls.last().unwrap();
    let prompt: Value = serde_json::from_str(last["input"][0]["text"].as_str().unwrap())?;
    Ok(prompt["untrusted_context"]["history"].clone())
}

#[tokio::test]
async fn a_pinned_report_outside_recent_history_preserves_target_totals() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    chat.simulator.answer(&greeting_run(&origin).to_string())?;
    let request = chat.send(Uuid::now_v7(), "/run Check the greeting").await?;
    assert_eq!(
        chat.settled(request.id).await?.status,
        MessageStatus::Completed
    );
    let first = chat.scope.runs().await?[0].id;
    let app = Router::new().route("/greeting", get(|| async { "Hello" }));
    let frozen = chat.serve_until_finished(first, listener, app).await?;
    assert_eq!(frozen.assessment.verdict, Verdict::Pass);
    chat.dispatcher.shutdown().await;

    // Later plans need only exist. No other product calls are necessary.
    let mut detail = chat.scope.detail().await?;
    let bindings: Vec<_> = chat.service.bindings.values().cloned().collect();
    let mut latest = first;
    for i in 1..=8 {
        detail.definition.actions[0].description = format!("Later revision {i}");
        let edit = SaveDefinition {
            revision: detail.target.revision,
            definition: detail.definition,
            reason: format!("Edit {i}"),
        };
        let cmd = Command::new("definition", Uuid::now_v7(), &edit)?;
        detail = chat.scope.save_definition(&cmd, &edit).await?;
        let run = crate::prepare_run_with_bindings(
            &detail,
            &frozen.plan.scope,
            None,
            "Tester",
            &bindings,
        )?;
        let cmd = Command::new("run", Uuid::now_v7(), &run.plan.digest)?;
        latest = chat
            .scope
            .create_run(&cmd, detail.target.revision, &run)
            .await?
            .id;
    }
    let unknown = Uuid::now_v7();
    let attached =
        format!("/review Check {unknown}\n\nAirStrike context (reference only)\nRun {first}.");
    let pinned = review(&chat, &attached).await?;
    assert_eq!(pinned["total_runs"], 9);
    assert_eq!(pinned["total_revisions"], detail.target.revision);
    assert_eq!(pinned["recent_revisions"].as_array().unwrap().len(), 8);
    let recent = pinned["recent_runs"].as_array().unwrap();
    assert_eq!(recent.len(), 8);
    assert!(recent.iter().all(|r| r["id"] != first.to_string()));
    assert_eq!(pinned["reviewed_run"]["id"], first.to_string());
    assert_eq!(pinned["reviewed_run"]["verdict"], "pass");
    let missing = review(&chat, &format!("Summarize {unknown}")).await?;
    assert!(missing["reviewed_run"].is_null());
    let default = review(&chat, "Summarize the latest run").await?;
    assert_eq!(default["reviewed_run"]["id"], latest.to_string());
    chat.service.shutdown().await;
    Ok(())
}
