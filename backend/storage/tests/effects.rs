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
