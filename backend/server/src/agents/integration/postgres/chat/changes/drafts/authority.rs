use super::*;

#[tokio::test]
async fn approving_each_draft_offline_changes_only_its_origin() -> anyhow::Result<()> {
    let Some(mut chat) = with_drafts().await? else {
        return Ok(());
    };
    chat.service = Agents::new(Default::default(), Default::default());
    let actor = crate::agents::integration::postgres::operator(&chat.store, &chat.scope).await?;
    let before = chat.scope.detail().await?;
    let mut expected = serde_json::to_value(before.definition)?;
    let mut revision = before.target.revision;
    assert!(
        chat.send(Uuid::now_v7(), "/approve host runner @1")
            .await
            .is_err()
    );
    for (kind, key) in DRAFTS {
        let command = format!("/approve {kind} {key} @{revision}");
        let denied = chat.send_as(&actor, Uuid::now_v7(), &command).await;
        assert!(matches!(denied, Err(Error::Invalid(reason)) if reason.contains("owner")));
        let id = Uuid::now_v7();
        let turn = chat.send(id, &command).await?;
        let done = chat.settled(turn.id).await?;
        assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
        assert!(done.model.is_empty());
        assert_eq!(chat.send(id, &command).await?, turn);
        revision += 1;
        let saved = chat.scope.detail().await?;
        assert_eq!(saved.target.revision, revision);
        expected[format!("{kind}s")][0]["origin"] = json!("approved");
        assert_eq!(serde_json::to_value(saved.definition)?, expected);
    }
    let repeat = chat.send(Uuid::now_v7(), "/approve program parse").await?;
    assert_eq!(
        chat.settled(repeat.id).await?.status,
        MessageStatus::Completed
    );
    assert_eq!(chat.scope.detail().await?.target.revision, revision);
    assert_eq!(
        chat.scope.messages(None).await?.len(),
        (DRAFTS.len() + 2) * 2
    );
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert!(chat.scope.runs().await?.is_empty());
    Ok(())
}
