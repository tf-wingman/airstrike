mod common;

use airstrike_model::{Access, CreateTarget, Definition, Target};
use airstrike_storage::{Command, Error, Store};
use uuid::Uuid;

#[tokio::test]
async fn concurrent_target_creation_commits_once_and_replays_the_original_response()
-> anyhow::Result<()> {
    let Some((_, actor, first)) = common::fixture().await? else {
        return Ok(());
    };
    // Exercise the reservation race with a nonstandard role default. A
    // transaction snapshot taken before the competing commit would miss it.
    let mut url = std::env::var("AIRSTRIKE_TEST_DATABASE_URL")?;
    url.push(if url.contains('?') { '&' } else { '?' });
    url.push_str("options=-c%20default_transaction_isolation%3Dserializable");
    let store = Store::connect(&url).await?;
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

#[tokio::test]
async fn archive_is_readable_and_restore_does_not_revive_old_leases() -> anyhow::Result<()> {
    use airstrike_model::UpdateTarget;

    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let request = |revision, archived| UpdateTarget {
        revision,
        archived,
        name: "New name".into(),
        description: "Description".into(),
        source: "project".into(),
        source_revision: "v2".into(),
    };
    let command = |req: &UpdateTarget| Command::new("patch", Uuid::now_v7(), req);
    let metadata = request(1, false);
    let updated = scope.update_target(&command(&metadata)?, &metadata).await?;
    assert_eq!(updated.name, metadata.name);
    assert_eq!(updated.source_revision, metadata.source_revision);
    assert_eq!(updated.revision, 2);
    let lease = scope.acquire_lease(Uuid::now_v7(), 60).await?.unwrap();
    let archive = request(2, true);
    let cmd = command(&archive)?;
    let archived = scope.update_target(&cmd, &archive).await?;
    assert_eq!(scope.update_target(&cmd, &archive).await?, archived);
    assert!(archived.archived);
    assert_eq!(scope.detail().await?.target, archived);
    assert!(matches!(
        scope.acquire_lease(Uuid::now_v7(), 10).await,
        Err(Error::Conflict(_))
    ));
    let restore = request(3, false);
    let restored = scope.update_target(&command(&restore)?, &restore).await?;
    assert!(!restored.archived);
    assert_eq!(scope.revisions().await?.len(), 4);
    assert_eq!(scope.definition(4).await?, scope.definition(1).await?);
    assert!(matches!(
        scope.with_lease(lease).renew_lease(30).await,
        Err(Error::Conflict(_))
    ));
    let next = scope.acquire_lease(Uuid::now_v7(), 30).await?.unwrap();
    assert!(next.generation > lease.generation);
    common::run(&store, &actor, &restored).await?;
    let again = request(4, true);
    assert!(matches!(
        scope.update_target(&command(&again)?, &again).await,
        Err(Error::Conflict(_))
    ));
    Ok(())
}
