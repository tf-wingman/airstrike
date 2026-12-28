//! Run the operator binary against a disposable database only.
#![cfg(unix)]

use airstrike_core::{evaluator, planner};
use airstrike_server::{
    artifacts::ArtifactStore,
    config::{Config, initialize},
};
use airstrike_storage::Command;
use airstrike_workers::WorkerFile;
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};
use uuid::Uuid;

#[path = "../../storage/tests/common/mod.rs"]
mod common;

#[tokio::test]
async fn verify_checks_every_owned_object_without_recovering_work() -> Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let database = std::env::var("AIRSTRIKE_TEST_DATABASE_URL")?;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("operator/server.toml");
    let data = temp.path().join("state");
    initialize(&path, &data, None)?;
    let mut config = Config::read(&path)?;
    config.web_dir = Some(temp.path().join("unavailable-web-client"));
    config.principals[0].id = owner.id;
    fs::write(&path, toml::to_string(&config)?)?;
    let objects = ArtifactStore::new(data.join("objects"))?;
    let scope = store.scope(owner.id, target.id);
    let mut run = common::draft(&store, &owner, &target).await?;
    run.plan.digest = planner::plan_digest(&run.plan);
    run.assessment = evaluator::assess(&run);
    let command = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    scope.create_run(&command, target.revision, &run).await?;
    let job = &run.jobs[0];
    // Simulate interrupted delivery after committing the file but before
    // including it in the attempt's observations.
    let artifact = objects
        .put(
            &scope,
            run.id,
            job.id,
            job.trials[0].attempts[0].id,
            WorkerFile {
                name: "private.bin".into(),
                media_type: "application/octet-stream".into(),
                data: vec![0, 1, 2],
            },
        )
        .await?;
    let verify = |id: Option<Uuid>| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_airstrike-server"));
        cmd.env_clear()
            .env("AIRSTRIKE_CONFIG", &path)
            .env("DATABASE_URL", &database)
            .arg("verify");
        if let Some(id) = id {
            cmd.arg("--target").arg(id.to_string()).arg("--history");
        }
        cmd.output()
    };
    let frozen = scope.run(run.id).await?;
    let result = verify(None)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout)?,
        json!({
            "targets":1,"runs":1,"artifacts":1,"bytes":3,"open_runs":1,
            "quarantined_jobs":0,"unregistered":0
        })
    );
    assert_eq!(scope.run(run.id).await?, frozen);
    let other = common::actor(&store).await?;
    let foreign = common::target(&store, &other).await?;
    assert!(!verify(Some(foreign.id))?.status.success());

    let lock = fs::File::open(&data)?;
    lock.try_lock()?;
    assert!(!verify(None)?.status.success());
    drop(lock);
    let history = verify(Some(target.id))?;
    assert!(
        history.status.success(),
        "{}",
        String::from_utf8_lossy(&history.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&history.stdout)?["revisions"],
        1
    );

    let (key, _) = scope.artifact(run.id, artifact.id).await?;
    let file = data.join("objects").join(key);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    fs::write(&file, [0, 1, 3])?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o400))?;
    let result = verify(None)?;
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    let message = String::from_utf8(result.stderr)?;
    assert!(message.contains(&artifact.id.to_string()));
    assert!(!message.contains("private.bin"));
    assert!(!message.contains(&database));
    Ok(())
}
