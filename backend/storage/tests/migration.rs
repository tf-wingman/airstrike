//! Run only against a disposable PostgreSQL installation selected explicitly.
use airstrike_storage::{Actor, Error, Store};
use uuid::Uuid;

#[tokio::test]
async fn migrations_are_repeatable_and_the_service_rejects_an_owner_login() -> anyhow::Result<()> {
    let Ok(url) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
        return Ok(());
    };
    let migration_url = std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?;
    Store::migrate(&migration_url).await?;
    Store::migrate(&migration_url).await?;
    assert!(matches!(
        Store::connect(&migration_url).await,
        Err(Error::Invalid(_))
    ));
    let store = Store::connect(&url).await?;
    store.ping().await?;
    let actor = Actor {
        id: Uuid::now_v7(),
        name: "New principal".into(),
    };
    store.ensure_actor(&actor).await?;
    store.ensure_actor(&actor).await?;
    assert!(store.targets(actor.id).await?.is_empty());
    Ok(())
}
