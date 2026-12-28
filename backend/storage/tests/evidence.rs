mod common;

use airstrike_model::Artifact;
use airstrike_storage::Error;
use uuid::Uuid;

#[tokio::test]
async fn immutable_evidence_retries_are_bound_to_a_single_producer() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let job = &run.jobs[0];
    let attempt = job.trials[0].attempts[0].id;
    let file = Artifact {
        id: Uuid::now_v7(),
        name: "capture.png".into(),
        media_type: "image/png".into(),
        bytes: 12,
        digest: "a".repeat(64),
    };
    let put = || scope.record_artifact(run.id, Some(job.id), Some(attempt), "key", &file);
    assert!(!scope.artifact_recorded(run.id, file.id).await?);
    put().await?;
    put().await?;
    assert!(scope.artifact_recorded(run.id, file.id).await?);
    assert_eq!(
        scope.artifact(run.id, file.id).await?,
        ("key".into(), file.clone())
    );
    assert!(matches!(
        scope
            .record_artifact(run.id, Some(job.id), None, "key", &file)
            .await,
        Err(Error::Conflict(_))
    ));
    let other = common::target(&store, &actor).await?;
    let other_scope = store.scope(actor.id, other.id);
    assert!(matches!(
        other_scope.artifact(run.id, file.id).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        scope.artifact(Uuid::now_v7(), file.id).await,
        Err(Error::NotFound)
    ));
    let second = common::run(&store, &actor, &other).await?;
    let another_file = Artifact {
        id: Uuid::now_v7(),
        ..file
    };
    assert!(matches!(
        other_scope
            .record_artifact(second.id, Some(job.id), Some(attempt), "key", &another_file)
            .await,
        Err(Error::Invalid(_))
    ));
    let events = scope.events(0, 100).await?;
    assert_eq!(
        events
            .entries
            .iter()
            .filter(|e| e.kind == "artifact.recorded")
            .count(),
        1
    );
    Ok(())
}
