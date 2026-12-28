#[cfg(target_os = "linux")]
#[tokio::test]
async fn discovery_uses_granted_source_and_endorsement_needs_no_model_call() -> anyhow::Result<()> {
    use super::*;
    use airstrike_model::Origin;
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let project = chat.simulator.0.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(
        project.join("README.md"),
        "Use the greeting endpoint to return the welcome banner.",
    )?;
    std::fs::write(project.join(".env"), "DUMMY=private-config")?;
    chat.service.sources = crate::discovery::Sources::new(std::collections::BTreeMap::from([(
        chat.scope.target_id(),
        project,
    )]))?;
    let proposal = serde_json::json!({
        "answer":"Added an inferred greeting action.",
        "changes":{"actions":[{"key":"greeting","name":"Greet","source":"README.md:1"}]}
    })
    .to_string();
    chat.simulator.answer(&proposal)?;
    let turn = chat
        .send(Uuid::now_v7(), "/discover Find the relevant actions")
        .await?;
    let done = chat.settled(turn.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    let updated = chat.scope.detail().await?;
    assert_eq!(updated.target.revision, 2);
    assert_eq!(updated.definition.actions[0].origin, Origin::Inferred);
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 1);
    let prompt = calls[0]["input"][0]["text"].as_str().unwrap();
    assert!(prompt.contains("welcome banner"));
    assert!(!prompt.contains("private-config"));
    assert!(
        chat.send(Uuid::now_v7(), "/approve action greeting @1")
            .await
            .is_err()
    );
    let key = Uuid::now_v7();
    let approval = "/approve action greeting @2";
    let turn = chat.send(key, approval).await?;
    let done = chat.settled(turn.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    assert!(done.model.is_empty());
    let updated = chat.scope.detail().await?;
    assert_eq!(updated.target.revision, 3);
    assert_eq!(updated.definition.actions[0].origin, Origin::Approved);
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert_eq!(chat.scope.messages(None).await?.len(), 4);
    Ok(())
}
