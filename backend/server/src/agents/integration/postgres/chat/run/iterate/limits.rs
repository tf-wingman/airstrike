use super::*;

#[tokio::test]
async fn a_host_without_cases_or_campaign_cannot_start_an_iteration() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    let original = chat.scope.detail().await?;
    let mut proposal = greeting_run(&origin);
    proposal["launch"] = json!({"host":"test"});
    chat.simulator.answer(&proposal.to_string())?;
    let request = chat.send(Uuid::now_v7(), "/iterate").await?;
    let settled = chat.settled(request.id).await?;
    assert_eq!(settled.status, MessageStatus::Failed);
    assert_eq!(chat.scope.detail().await?, original);
    assert!(chat.scope.runs().await?.is_empty());
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn identical_and_empty_follow_ups_skip_the_second_run() -> anyhow::Result<()> {
    let unchanged: [fn(&Value) -> Value; 2] = [
        |first| first.clone(),
        |_| json!({"answer":"No further check needed."}),
    ];
    for proposal in unchanged {
        let Some(cycle) = exercise(proposal, async |_| Ok(())).await? else {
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
        assert_eq!(runs.len(), 1);
        assert_eq!(chat.scope.detail().await?.target.revision, 3);
        assert_eq!(chat.simulator.calls("turn/start")?.len(), 2);
        let messages = chat.scope.messages(None).await?;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].reply_to, Some(settled.id));
        assert!(messages[1].content.contains(&runs[0].id.to_string()));
    }
    Ok(())
}

#[tokio::test]
async fn a_follow_up_cannot_change_the_product_request() -> anyhow::Result<()> {
    let replace = |first: &Value| {
        let mut next = improve(first);
        let task = &mut next["changes"]["cases"][0]["steps"][0]["task"];
        task["method"] = json!("POST");
        next
    };
    let Some(cycle) = exercise(replace, async |_| Ok(())).await? else {
        return Ok(());
    };
    let current = cycle.chat.scope.detail().await?;
    assert_eq!(cycle.chat.simulator.calls("turn/start")?.len(), 2);
    assert_eq!(cycle.runs.len(), 1);
    assert_eq!(current.target.revision, cycle.runs[0].plan.revision);
    assert_eq!(current.definition, cycle.runs[0].plan.definition);
    Ok(())
}
