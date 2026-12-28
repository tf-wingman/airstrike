use super::*;

#[tokio::test]
async fn offline_approval_locks_drafts_without_enabling_them() -> anyhow::Result<()> {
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
    chat.service = chat.simulator.service(chat.scope.target_id());
    reject_overrides(&chat).await
}

async fn reject_overrides(chat: &Chat) -> anyhow::Result<()> {
    let original = chat.scope.detail().await?;
    for (kind, key) in DRAFTS {
        let group = format!("{kind}s");
        let mut row = drafts()[&group][0].clone();
        row["name"] = json!("Attempted replacement");
        for reply in [
            json!({"answer":"Replace.", "changes":{(&group):[row]}}),
            json!({"answer":"Remove.", "remove":{(&group):[key]}}),
        ] {
            let done = propose(chat, &chat.scope, "/edit Revise this draft", reply).await?;
            assert_eq!(done.status, MessageStatus::Failed, "{kind}");
            assert!(done.error.contains("protected"), "{kind}: {}", done.error);
            assert_eq!(chat.scope.detail().await?, original);
        }
    }
    Ok(())
}

#[tokio::test]
async fn enrolled_hosts_and_effective_records_stay_protected() -> anyhow::Result<()> {
    let Some(mut chat) = with_drafts().await? else {
        return Ok(());
    };
    let binding = ("local".into(), Uuid::now_v7().to_string());
    chat.store = chat.store.with_bindings([binding].into());
    chat.scope = chat
        .store
        .scope(chat.scope.actor_id(), chat.scope.target_id());
    let mut current = chat.scope.detail().await?;
    let def = &mut current.definition;
    def.hosts[0].binding = "local".into();
    def.resources[0].disabled = false;
    def.dimensions[0].origin = None; // Existing row from before provenance was recorded.
    def.campaigns[0].retired = true;
    def.programs[0].active = true;
    let edit = airstrike_model::SaveDefinition {
        revision: current.target.revision,
        definition: current.definition,
        reason: "Owner enabled inventory and retired the smoke suite".into(),
    };
    let command = Command::new("definition", Uuid::now_v7(), &edit)?;
    chat.scope.save_definition(&command, &edit).await?;
    for (kind, key) in DRAFTS {
        let result = chat
            .send(Uuid::now_v7(), &format!("/approve {kind} {key}"))
            .await;
        assert!(matches!(result, Err(Error::Invalid(_))), "{kind}");
    }
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    reject_overrides(&chat).await?;
    chat.scope.check_bindings(&edit.definition).await?;
    Ok(())
}

#[tokio::test]
async fn activation_requires_a_new_clone_key_in_chat() -> anyhow::Result<()> {
    let Some(chat) = with_drafts().await? else {
        return Ok(());
    };
    let original = chat.scope.detail().await?;
    let activate = |key: &str, parent: &str| {
        json!({
            "answer":"Enable the parser.",
            "changes":{"programs":[{"key":key,"parent":parent,"kind":"parser","active":true,"content":"{}"}]}
        })
    };
    let prompt = "/edit Enable the parser";
    let reply = activate("parse", "result_parser");
    let denied = propose(&chat, &chat.scope, prompt, reply).await?;
    assert_eq!(denied.status, MessageStatus::Failed);
    assert_eq!(chat.scope.detail().await?, original);

    let reply = activate("enabled-parser", "parse");
    let done = propose(&chat, &chat.scope, "/edit Create an active clone", reply).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    let programs = chat.scope.detail().await?.definition.programs;
    assert_eq!(programs.len(), 2);
    assert_eq!(programs[0], original.definition.programs[0]);
    assert_eq!(programs[1].key, "enabled-parser");
    assert_eq!(programs[1].parent, "parse");
    assert!(programs[1].active);
    Ok(())
}
