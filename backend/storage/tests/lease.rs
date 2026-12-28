mod common;

use airstrike_model::{LogEntry, State};
use airstrike_storage::Error;
use std::time::Duration;
use uuid::Uuid;

#[tokio::test]
async fn only_one_scheduler_can_publish_and_release_never_reuses_a_generation() -> anyhow::Result<()>
{
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let (left, right) = tokio::try_join!(
        scope.acquire_lease(Uuid::now_v7(), 30),
        scope.acquire_lease(Uuid::now_v7(), 30)
    )?;
    let lease = left.xor(right).expect("exactly one claimant");
    let worker = scope.with_lease(lease);
    worker.renew_lease(60).await?;
    let other = common::target(&store, &actor).await?;
    let wrong = store.scope(actor.id, other.id).with_lease(lease);
    assert!(matches!(wrong.renew_lease(1).await, Err(Error::Forbidden)));
    worker.release_lease().await?;
    let replacement = scope.acquire_lease(lease.holder, 30).await?.unwrap();
    assert_eq!(replacement.generation, lease.generation + 1);
    assert!(matches!(
        worker.release_lease().await,
        Err(Error::Conflict(_))
    ));
    let lines = [LogEntry {
        run_id: run.id,
        message: "receipt".into(),
        ..Default::default()
    }];
    assert!(matches!(
        worker.append_logs(run.id, &lines).await,
        Err(Error::Conflict(_))
    ));
    scope
        .with_lease(replacement)
        .append_logs(run.id, &lines)
        .await?;
    assert_eq!(
        scope.logs(run.id, None, None, 0, 10).await?.entries.len(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn scheduler_stalled_inside_a_transition_cannot_publish_after_expiry() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let lease = scope.acquire_lease(Uuid::now_v7(), 1).await?.unwrap();
    let worker = scope.with_lease(lease);
    let result = worker
        .update_run(run.id, None, |current| {
            // Simulate a paused scheduler after the initial lease check.
            std::thread::sleep(Duration::from_millis(1050));
            current.status = State::Stopping;
            Ok(None)
        })
        .await;
    assert!(matches!(result, Err(Error::Conflict(_))));
    assert_eq!(scope.run(run.id).await?, run);
    let takeover = scope.acquire_lease(Uuid::now_v7(), 30).await?.unwrap();
    assert!(takeover.generation > lease.generation);
    assert!(matches!(
        worker.renew_lease(30).await,
        Err(Error::Conflict(_))
    ));
    Ok(())
}
