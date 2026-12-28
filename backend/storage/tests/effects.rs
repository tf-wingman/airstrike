mod common;

use airstrike_storage::{Command, Error, Store};
use uuid::Uuid;

#[tokio::test]
async fn external_actions_survive_restart_without_duplicate_dispatch() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let key = Uuid::now_v7();
    let cmd = Command::new("interrupt", key, &"turn one")?;
    let (a, b) = tokio::join!(
        scope.begin_effect::<()>(&cmd),
        scope.begin_effect::<()>(&cmd)
    );
    assert!(matches!(
        (a, b),
        (Ok(None), Err(Error::Conflict(_))) | (Err(Error::Conflict(_)), Ok(None))
    ));
    let restarted = Store::connect(&std::env::var("AIRSTRIKE_TEST_DATABASE_URL")?).await?;
    let scope = restarted.scope(actor.id, target.id);
    assert!(matches!(
        scope.begin_effect::<()>(&cmd).await,
        Err(Error::Conflict(_))
    ));
    let wrong = Command::new("interrupt", key, &"turn two")?;
    assert!(matches!(
        scope.finish_effect(&wrong, ()).await,
        Err(Error::Conflict(_))
    ));
    scope.finish_effect(&cmd, ()).await?;
    assert_eq!(scope.begin_effect::<()>(&cmd).await?, Some(()));
    assert!(matches!(
        scope.finish_effect(&cmd, ()).await,
        Err(Error::Conflict(_))
    ));
    let probe = Command::new("probe", key, &"host")?;
    type Outcome = Result<String, String>;
    assert_eq!(scope.begin_effect::<Outcome>(&probe).await?, None);
    let response = scope
        .finish_effect(&probe, Outcome::Err("offline".into()))
        .await?;
    assert_eq!(scope.begin_effect::<Outcome>(&probe).await?, Some(response));
    Ok(())
}

#[tokio::test]
async fn scoped_replay_follows_the_actor_target_and_current_permissions() -> anyhow::Result<()> {
    use airstrike_model::{Access, Message, SaveDefinition};

    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let admin = store.scope(owner.id, target.id);
    let actor = common::actor(&store).await?;
    let scope = store.scope(actor.id, target.id);
    let grant = |role| Command::new("grant", Uuid::now_v7(), &(actor.id, role));
    admin
        .change_membership(&grant(Access::Operator)?, actor.id, Some(Access::Operator))
        .await?;
    let message = Message {
        id: Uuid::now_v7(),
        target_id: target.id,
        actor: actor.id,
        agent: "coordinator".into(),
        content: "Accept the revision".into(),
        ..Default::default()
    };
    let key = Uuid::now_v7();
    let cmd = Command::new("messages", key, &message.content)?;
    assert!(scope.lookup::<Message>(&cmd).await?.is_none());
    scope.add_message(Some(&cmd), &message).await?;
    let req = SaveDefinition {
        revision: target.revision,
        reason: "Apply the edit".into(),
        ..Default::default()
    };
    admin
        .save_definition(&Command::new("edit", Uuid::now_v7(), &req)?, &req)
        .await?;
    assert_eq!(scope.lookup::<Message>(&cmd).await?, Some(message));
    let mismatch = Command::new("messages", key, &"Other request")?;
    assert!(matches!(
        scope.lookup::<Message>(&mismatch).await,
        Err(Error::Conflict(_))
    ));
    assert!(admin.lookup::<Message>(&cmd).await?.is_none());
    let other = common::target(&store, &actor).await?;
    assert!(
        store
            .scope(actor.id, other.id)
            .lookup::<Message>(&cmd)
            .await?
            .is_none()
    );
    admin
        .change_membership(&grant(Access::Viewer)?, actor.id, Some(Access::Viewer))
        .await?;
    assert!(matches!(
        scope.lookup::<Message>(&cmd).await,
        Err(Error::Forbidden)
    ));
    Ok(())
}
