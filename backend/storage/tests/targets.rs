mod common;

use airstrike_model::{Access, CreateTarget, Definition, Target};
use airstrike_storage::{Command, Error};
use uuid::Uuid;

#[tokio::test]
async fn concurrent_target_creation_commits_once_and_replays_the_original_response()
-> anyhow::Result<()> {
    let Some((store, actor, first)) = common::fixture().await? else {
        return Ok(());
    };
    let req = CreateTarget {
        name: "Second".into(),
        ..Default::default()
    };
    let key = Uuid::now_v7();
    let cmd = Command::new("create", key, &req)?;
    let definition = Definition::default();
    let create = || store.create_target(actor.id, &cmd, &req, &definition);
    let (one, two) = tokio::try_join!(create(), create())?;
    assert_eq!(one, two);
    assert_ne!(one.id, first.id);
    assert_eq!(one.revision, 1);
    assert_eq!(one.access, Access::Owner);
    assert_eq!(store.targets(actor.id).await?.len(), 2);
    assert_eq!(
        store.lookup::<Target>(actor.id, None, &cmd).await?,
        Some(one.clone())
    );
    let wrong = Command::new("create", key, &first)?;
    assert!(matches!(
        store
            .create_target(actor.id, &wrong, &req, &definition)
            .await,
        Err(Error::Conflict(_))
    ));
    let scope = store.scope(actor.id, one.id);
    assert_eq!(scope.detail().await?.target, one);
    assert_eq!(scope.definition(1).await?, definition);
    assert_eq!(scope.revisions().await?[0].actor, actor.name);
    assert_eq!(scope.events(0, 10).await?.entries.len(), 1);
    let outsider = common::actor(&store).await?;
    assert!(store.targets(outsider.id).await?.is_empty());
    assert!(matches!(
        store.scope(outsider.id, one.id).detail().await,
        Err(Error::NotFound)
    ));
    assert_eq!(scope.detail().await?.definition, definition);
    Ok(())
}
