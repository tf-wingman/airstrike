mod common;

use airstrike_model::{Access, Definition, SaveDefinition};
use airstrike_storage::{Command, Error, Scope};
use serde_json::json;
use uuid::Uuid;

async fn save(scope: &Scope, revision: i32, definition: Definition) -> anyhow::Result<()> {
    let request = SaveDefinition {
        revision,
        definition,
        reason: "Manual edit".into(),
    };
    let cmd = Command::new("definition", Uuid::now_v7(), &request)?;
    scope.save_definition(&cmd, &request).await?;
    Ok(())
}

#[tokio::test]
async fn discovery_respects_removals_until_manual_restoration() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    assert!(scope.removed_keys().await?.is_empty());
    let original: Definition = serde_json::from_value(json!({
        "hosts":[{"key":"local","test":true}],
        "resources":[{"key":"disk","hosts":["local"],"capacity":1}],
        "dimensions":[{"key":"locale","values":["en"]}],
        "matrices":[{
            "key":"editing","name":"Editing","origin":"manual",
            "dimensions":["locale"],"columns":["action:open","action:save"],
            "variants":[{"config":{"locale":"en"},"cells":{"action:open":"required","action:save":"off"}}]
        }],
        "actions":[{"key":"save"},{"key":"open"},{"key":"keep"}],
        "behaviors":[{"key":"success","action":"open"}],
        "cases":[{"key":"basic","steps":[{"key":"start","action":"open","behaviors":["success"],
            "task":{"kind":"echo","text":"ok"}}]}],
        "campaigns":[{"key":"smoke","cases":["basic"]}],
        "programs":[{"key":"parse","kind":"parser","parent":"result_parser","content":"{}"}]
    }))?;
    save(&scope, 1, original.clone()).await?;
    assert_eq!(scope.detail().await?.definition, original);
    scope.prevent_reintroduction(&original).await?;
    let current: Definition = serde_json::from_value(json!({"actions":[{"key":"keep"}]}))?;
    save(&scope, 2, current.clone()).await?;
    scope.prevent_reintroduction(&current).await?;
    let removed = scope.removed_keys().await?;
    assert_eq!(
        serde_json::to_value(removed)?,
        json!({
            "hosts":["local"],"resources":["disk"],"dimensions":["locale"],"matrices":["editing"],
            "actions":["open","save"],"behaviors":["success"],"cases":["basic"],
            "campaigns":["smoke"],"programs":["parse"]
        })
    );
    let proposal: Definition = serde_json::from_value(json!({"cases":[{"key":"basic"}]}))?;
    assert!(matches!(scope.prevent_reintroduction(&proposal).await,
        Err(Error::Conflict(message)) if message.contains("cases") && message.contains("basic")));
    let proposal = Definition {
        matrices: original.matrices.clone(),
        ..Default::default()
    };
    assert!(matches!(scope.prevent_reintroduction(&proposal).await,
        Err(Error::Conflict(message)) if message.contains("matrices") && message.contains("editing")));
    let second = common::target(&store, &actor).await?;
    store
        .scope(actor.id, second.id)
        .prevent_reintroduction(&original)
        .await?;
    let user = common::actor(&store).await?;
    let cmd = Command::new("members", Uuid::now_v7(), &user.id)?;
    scope
        .change_membership(&cmd, user.id, Some(Access::Viewer))
        .await?;
    assert!(matches!(
        store.scope(user.id, target.id).removed_keys().await,
        Err(Error::Forbidden)
    ));
    save(&scope, 3, original.clone()).await?;
    assert_eq!(scope.definition(2).await?, original);
    assert!(scope.removed_keys().await?.is_empty());
    scope.prevent_reintroduction(&original).await?;
    Ok(())
}
