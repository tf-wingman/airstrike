//! Every test uses a fresh actor and Target on an explicitly selected,
//! disposable database. Development and production URLs are never inferred.
use airstrike_model::{CreateTarget, Definition, Target};
use airstrike_storage::{Actor, Command, Store};
use uuid::Uuid;

mod run;
#[allow(unused_imports)]
pub use run::{draft, run};

pub async fn actor(store: &Store) -> anyhow::Result<Actor> {
    let actor = Actor {
        id: Uuid::now_v7(),
        name: "Storage tester".into(),
    };
    store.ensure_actor(&actor).await?;
    Ok(actor)
}

pub async fn target(store: &Store, actor: &Actor) -> anyhow::Result<Target> {
    let req = CreateTarget {
        name: format!("Project {}", Uuid::now_v7()),
        source: "fixture".into(),
        source_revision: "v1".into(),
        description: "Storage fixture".into(),
    };
    let cmd = Command::new("create", Uuid::now_v7(), &req)?;
    Ok(store
        .create_target(actor.id, &cmd, &req, &Definition::default())
        .await?)
}

pub async fn fixture() -> anyhow::Result<Option<(Store, Actor, Target)>> {
    let Ok(url) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
        return Ok(None);
    };
    Store::migrate(&std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?).await?;
    let store = Store::connect(&url).await?;
    let actor = actor(&store).await?;
    let target = target(&store, &actor).await?;
    Ok(Some((store, actor, target)))
}
