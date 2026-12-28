//! Run against a disposable PostgreSQL instance with AIRSTRIKE_TEST_DATABASE_URL
//! and AIRSTRIKE_TEST_MIGRATION_URL set. Share the persisted attempt fixture.
use super::*;
use airstrike_storage::Command;

use crate::storage_test as common;

#[tokio::test]
async fn downloads_follow_the_original_run_and_current_membership() -> anyhow::Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let root = tempfile::tempdir()?;
    let objects = ArtifactStore::new(root.path().join("objects"))?;
    let scope = store.scope(owner.id, target.id);
    let run = common::run(&store, &owner, &target).await?;
    let job = &run.jobs[0];
    let attempt = job.trials[0].attempts[0].id;
    let file = WorkerFile {
        name: "sample.bin".into(),
        media_type: "application/octet-stream".into(),
        data: vec![0, 1, 255],
    };
    let artifact = objects
        .put(&scope, run.id, job.id, attempt, file.clone())
        .await?;
    let id = artifact.id;
    let other = common::target(&store, &owner).await?;
    let other_scope = store.scope(owner.id, other.id);
    assert!(matches!(
        objects.get(&other_scope, run.id, id).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        objects.get(&scope, Uuid::now_v7(), id).await,
        Err(Error::NotFound)
    ));

    let actor = common::actor(&store).await?;
    let viewer = store.scope(actor.id, target.id);
    let change = |access| Command::new("members", Uuid::now_v7(), &(actor.id, access));
    scope
        .change_membership(
            &change(Some(Access::Viewer))?,
            actor.id,
            Some(Access::Viewer),
        )
        .await?;
    assert_eq!(
        objects.get(&viewer, run.id, id).await?,
        (artifact, file.data.clone())
    );
    let (_, pending, upload) = objects.stage(target.id, run.id, file.clone())?;
    assert!(matches!(
        objects.unregistered(&viewer).await,
        Err(Error::Forbidden)
    ));
    assert!(objects.unregistered(&scope).await?.is_empty());
    drop(upload);
    assert!(objects.unregistered(&other_scope).await?.is_empty());
    assert_eq!(objects.unregistered(&scope).await?, [(run.id, pending.id)]);
    assert!(objects.get(&scope, run.id, pending.id).await.is_err());
    assert!(
        objects
            .put(&viewer, run.id, job.id, attempt, file)
            .await
            .is_err()
    );
    scope
        .change_membership(&change(None)?, actor.id, None)
        .await?;
    assert!(objects.get(&viewer, run.id, id).await.is_err());

    let (key, _) = scope.artifact(run.id, id).await?;
    std::fs::remove_file(root.path().join("objects").join(key))?;
    assert!(matches!(
        objects.get(&scope, run.id, id).await,
        Err(Error::Conflict(_))
    ));
    Ok(())
}

#[tokio::test]
async fn redelivery_after_restart_reuses_verified_bytes_for_the_same_step() -> anyhow::Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let root = tempfile::tempdir()?;
    let objects = ArtifactStore::new(root.path().join("objects"))?;
    let scope = store.scope(owner.id, target.id);
    let run = common::run(&store, &owner, &target).await?;
    let job = &run.jobs[0];
    let trial = &job.trials[0];
    let mut work = airstrike_core::execution::Work {
        run_id: run.id,
        job_id: job.id,
        trial_id: trial.id,
        attempt_id: trial.attempts[0].id,
        assignment_key: job.assignment_key.clone(),
        host: job.host.clone(),
        binding: String::new(),
        outputs: Default::default(),
        attachments: Vec::new(),
        step: airstrike_model::Step {
            key: "home".into(),
            ..Default::default()
        },
    };
    let mut file = WorkerFile {
        name: "browser.png".into(),
        media_type: "image/png".into(),
        data: vec![1, 2, 3],
    };
    let (first, simultaneous) = tokio::try_join!(
        objects.put_step(&scope, &work, file.clone()),
        objects.put_step(&scope, &work, file.clone())
    )?;
    assert_eq!(first, simultaneous);
    let reopened = ArtifactStore::new(root.path().join("objects"))?;
    assert_eq!(reopened.put_step(&scope, &work, file.clone()).await?, first);
    assert_eq!(
        reopened.get_step(&scope, &work, "home", &first).await?,
        file
    );
    let mut wrong = work.clone();
    wrong.attempt_id = Uuid::now_v7();
    assert!(
        reopened
            .get_step(&scope, &wrong, "home", &first)
            .await
            .is_err()
    );
    let mut forged = first.clone();
    forged.bytes += 1;
    assert!(
        reopened
            .get_step(&scope, &work, "home", &forged)
            .await
            .is_err()
    );
    file.data[0] = 9;
    assert!(
        reopened
            .put_step(&scope, &work, file.clone())
            .await
            .is_err()
    );
    assert!(reopened.unregistered(&scope).await?.is_empty());
    work.step.key = "details".into();
    let second = reopened.put_step(&scope, &work, file.clone()).await?;
    assert_ne!(first.id, second.id);
    assert!(
        reopened
            .get_step(&scope, &work, "home", &second)
            .await
            .is_err()
    );
    let (key, _) = scope.artifact(run.id, second.id).await?;
    std::fs::remove_file(root.path().join("objects").join(key))?;
    assert!(
        reopened
            .get_step(&scope, &work, "details", &second)
            .await
            .is_err()
    );
    assert!(reopened.put_step(&scope, &work, file).await.is_err());
    Ok(())
}
