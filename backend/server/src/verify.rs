//! An offline restore drill must never start a worker, register a principal,
//! reconnect a provider, retry a command or create an empty evidence tree.

use crate::instance;
use airstrike_core::evaluator;
use airstrike_model::{Access, Artifact, Run};
use airstrike_server::{artifacts::ArtifactStore, config::Config};
use airstrike_storage::{Scope, Store};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

#[derive(Default, Serialize)]
pub(super) struct Totals {
    targets: usize,
    runs: usize,
    artifacts: usize,
    bytes: u64,
    open_runs: usize,
    quarantined_jobs: usize,
    unregistered: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    revisions: Option<u64>,
}

pub(super) async fn installation(
    config: &Config,
    url: &str,
    target: Option<Uuid>,
    history: bool,
) -> Result<Totals> {
    let objects = ArtifactStore::open_existing(config.data_dir.join("objects"))?;
    let _directory = instance::lock_state(&config.data_dir)?;
    let mut lease = instance::lock_database(url).await?;
    let store = Store::connect(url).await?;
    tokio::select! {
        result = instance::monitor(&mut lease) => {
            result?;
            anyhow::bail!("Installation lock lost")
        },
        result = verify(config, &store, &objects, target, history) => result,
    }
}

async fn verify(
    config: &Config,
    store: &Store,
    objects: &ArtifactStore,
    selected: Option<Uuid>,
    history: bool,
) -> Result<Totals> {
    let mut owners = BTreeMap::new();
    for user in &config.principals {
        for target in store.targets(user.id).await? {
            if target.access == Access::Owner && selected.is_none_or(|id| target.id == id) {
                owners.insert(target.id, user.id);
            }
        }
    }
    ensure!(
        !owners.is_empty(),
        "No matching Target has a configured owner"
    );
    let mut totals = Totals {
        revisions: history.then_some(0),
        ..Default::default()
    };
    for (target, owner) in owners {
        let scope = store.scope(owner, target);
        totals
            .check_target(&scope, objects)
            .await
            .with_context(|| format!("Cannot verify Target {target}"))?;
    }
    Ok(totals)
}

impl Totals {
    async fn check_target(&mut self, scope: &Scope, objects: &ArtifactStore) -> Result<()> {
        let mut before = None;
        loop {
            let page = scope.runs_page(32, before).await?;
            if page.is_empty() {
                break;
            }
            for summary in page {
                let run = scope.run(summary.id).await?;
                ensure!(
                    run.id == summary.id && run.target_id == scope.target_id(),
                    "Misplaced Run"
                );
                self.check_run(scope, objects, &run)
                    .await
                    .with_context(|| format!("Cannot verify Run {}", run.id))?;
                before = Some(run.id);
            }
        }
        // The historical snapshot preserves old quarantines after release.
        // Only unresolved ones should concern a restoring operator.
        for (_, jobs) in scope.scheduler_snapshot().await? {
            self.quarantined_jobs += jobs.len();
        }
        self.unregistered += objects.unregistered(scope).await?.len();
        self.targets += 1;
        Ok(())
    }

    async fn check_run(&mut self, scope: &Scope, objects: &ArtifactStore, run: &Run) -> Result<()> {
        if let Some(revisions) = &mut self.revisions {
            let last = scope.verify_run_history(run.id).await?;
            ensure!(last == run.revision, "Run revision mismatch");
            *revisions += u64::try_from(last)?;
        }
        evaluator::replay(run).map_err(anyhow::Error::msg)?;
        let mut expected = references(run)?;
        let mut after = None;
        loop {
            let ids = scope.artifact_ids(run.id, after).await?;
            if ids.is_empty() {
                break;
            }
            for id in ids {
                let (artifact, bytes) = objects
                    .get(scope, run.id, id)
                    .await
                    .with_context(|| format!("Cannot verify artifact {id}"))?;
                if let Some(reference) = expected.remove(&id) {
                    ensure!(*reference == artifact, "Mismatched artifact reference {id}");
                }
                self.artifacts += 1;
                self.bytes += bytes.len() as u64;
                after = Some(id);
            }
        }
        ensure!(
            expected.is_empty(),
            "A receipt refers to an unregistered artifact"
        );
        self.runs += 1;
        self.open_runs += usize::from(!run.status.terminal());
        Ok(())
    }
}

fn references(run: &Run) -> Result<HashMap<Uuid, &Artifact>> {
    let mut expected = HashMap::new();
    for file in run
        .jobs
        .iter()
        .flat_map(|job| &job.trials)
        .flat_map(|trial| &trial.attempts)
        .flat_map(|attempt| &attempt.observations)
        .flat_map(|observation| &observation.files)
    {
        if let Some(prior) = expected.insert(file.id, file) {
            ensure!(
                prior == file,
                "Inconsistent receipts for artifact {}",
                file.id
            );
        }
    }
    Ok(expected)
}
