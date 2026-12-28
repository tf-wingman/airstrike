//! Exercise the real lease, journal and PostgreSQL routes on an opt-in
//! disposable cluster. Use the storage suite's explicit test URL guard.

use super::*;
use airstrike_core::{execution, planner};
use airstrike_model::{ObservationState, Run, SaveDefinition};
use airstrike_storage::Command;
use airstrike_workers::WorkerProfile;
use serde_json::json;
use tokio_util::sync::CancellationToken;

#[path = "../../../storage/tests/common/mod.rs"]
mod common;

struct Fixture {
    _root: tempfile::TempDir,
    dispatcher: Dispatcher,
    scope: Scope,
    run: Run,
}

async fn launch(delay_ms: u32) -> anyhow::Result<Option<Fixture>> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(None);
    };
    let root = tempfile::tempdir()?;
    let identity = Uuid::now_v7().to_string();
    let store = store.with_bindings(BTreeMap::from([("local".into(), identity.clone())]));
    let scope = store.scope(actor.id, target.id);
    let worker = Worker::new(
        WorkerProfile {
            identity,
            ..Default::default()
        },
        root.path().to_owned(),
    )?;
    let dispatcher = Dispatcher::new(
        Arc::new(BTreeMap::from([("local".into(), worker)])),
        ArtifactStore::new(root.path().join("objects"))?,
        Agents::new(Default::default(), Default::default()),
    );
    let save = SaveDefinition {
        revision: target.revision,
        reason: "Exercise the dispatcher".into(),
        definition: serde_json::from_value(json!({
            "hosts": [{"key":"test", "name":"Test", "binding":"local", "test":true}],
            "actions": [{"key":"say", "name":"Say"}],
            "behaviors": [{"key":"ready", "name":"Ready", "action":"say",
                "check":{"field":"stdout", "value":"ready"}}],
            "cases": [{"key":"smoke", "name":"Smoke", "steps":[{
                "key":"echo", "action":"say", "behaviors":["ready"],
                "task":{"kind":"echo", "text":"ready", "delay_ms":delay_ms}
            }]}]
        }))?,
    };
    let command = Command::new("definition", Uuid::now_v7(), &save)?;
    let detail = scope.save_definition(&command, &save).await?;
    let plan = planner::compile(&detail, &Default::default()).map_err(anyhow::Error::msg)?;
    let run = execution::create(plan, &actor.name).map_err(anyhow::Error::msg)?;
    let command = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    let run = scope.create_run(&command, run.plan.revision, &run).await?;
    Ok(Some(Fixture {
        _root: root,
        dispatcher,
        scope,
        run,
    }))
}

impl Fixture {
    async fn admit(&self) -> Result<(Scope, Work)> {
        let lease = self
            .scope
            .acquire_lease(Uuid::now_v7(), LEASE_SECONDS)
            .await?
            .unwrap();
        let scope = self.scope.with_lease(lease);
        let mut work = None;
        scope
            .update_run(self.run.id, None, |run| {
                work = execution::admit(run, &[]).map_err(Error::Invalid)?;
                Ok(None)
            })
            .await?;
        Ok((scope, work.unwrap()))
    }
}

#[tokio::test]
async fn only_a_current_lease_can_invoke_and_retrieve_a_step() -> anyhow::Result<()> {
    let Some(f) = launch(0).await? else {
        return Ok(());
    };
    let (scope, work) = f.admit().await?;
    let runtime = &f.dispatcher.runtime;
    let plan = &f.run.plan;
    assert!(runtime.reconcile(&scope, plan, &work).await?.is_none());
    let obs = runtime
        .perform(&scope, plan, &work, CancellationToken::new())
        .await?;
    assert_eq!(obs.state, ObservationState::Completed);
    assert_eq!(obs.stdout, "ready");
    let logs = scope
        .logs(
            work.run_id,
            Some(work.job_id),
            Some(work.attempt_id),
            0,
            100,
        )
        .await?;
    assert!(
        logs.entries
            .iter()
            .any(|e| e.source == "stdout" && e.message == "ready")
    );
    assert_eq!(
        runtime
            .reconcile(&scope, plan, &work)
            .await?
            .unwrap()
            .stdout,
        "ready"
    );
    scope.release_lease().await?;
    assert!(
        runtime
            .perform(&scope, plan, &work, CancellationToken::new())
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn takeover_reconciles_only_verified_receipts_and_quarantines_the_rest() -> anyhow::Result<()>
{
    use airstrike_model::{State, Verdict};
    for known in [false, true] {
        let Some(f) = launch(0).await? else {
            return Ok(());
        };
        let (old, work) = f.admit().await?;
        let runtime = &f.dispatcher.runtime;
        if known {
            // Simulate a crash after the worker persisted the result but
            // before the first scheduler committed it to PostgreSQL.
            runtime
                .perform(&old, &f.run.plan, &work, CancellationToken::new())
                .await?;
        }
        old.release_lease().await?;
        let lease = f
            .scope
            .acquire_lease(Uuid::now_v7(), LEASE_SECONDS)
            .await?
            .unwrap();
        let scope = f.scope.with_lease(lease);
        for _ in 0..2 {
            let mut ledger = ledger::Ledger::default();
            let snapshot = scope.active_run(work.run_id).await?;
            let run = ledger.recover(runtime, &scope, snapshot).await?;
            let job = &run.jobs[0];
            assert_eq!(job.trials[0].attempts.len(), 1);
            let attempt = &job.trials[0].attempts[0];
            assert_eq!(attempt.id, work.attempt_id);
            assert_eq!(attempt.observations.len(), 1);
            let incidents = scope.incidents().await?;
            if known {
                assert_eq!(run.status, State::Finished);
                assert_eq!(run.assessment.verdict, Verdict::Pass);
                assert!(!job.quarantined);
                assert!(incidents.is_empty());
            } else {
                assert_eq!(run.status, State::Error);
                assert!(job.quarantined);
                assert_eq!(incidents.len(), 1);
                assert_eq!(incidents[0].job_id, Some(job.id));
            }
        }
        scope.release_lease().await?;
    }
    Ok(())
}

#[tokio::test]
async fn roster_commits_intent_before_dispatch_and_settles_once() -> anyhow::Result<()> {
    let Some(f) = launch(0).await? else {
        return Ok(());
    };
    let lease = f
        .scope
        .acquire_lease(Uuid::now_v7(), LEASE_SECONDS)
        .await?
        .unwrap();
    let scope = f.scope.with_lease(lease);
    let runtime = &f.dispatcher.runtime;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let (work, plan) = jobs.admit(&scope).await?.unwrap();
    assert!(jobs.admit(&scope).await?.is_none());
    let persisted = scope.run(f.run.id).await?;
    assert_eq!(execution::pending(&persisted).unwrap(), [work.clone()]);
    let obs = runtime
        .perform(&scope, &plan, &work, CancellationToken::new())
        .await?;
    jobs.record(runtime, &scope, &work, obs).await?;
    assert!(scope.work().await?.is_empty());
    assert!(jobs.refresh(&scope, &Default::default()).await?);
    assert!(jobs.admit(&scope).await?.is_none());
    scope.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn simultaneous_wakes_dispatch_one_terminal_receipt() -> anyhow::Result<()> {
    let Some(f) = launch(50).await? else {
        return Ok(());
    };
    for _ in 0..8 {
        f.dispatcher.spawn(f.scope.clone());
    }
    let completed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let run = f.scope.run(f.run.id).await?;
            if run.status.terminal() {
                return Result::Ok(run);
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await??;
    f.dispatcher.shutdown().await;
    assert_eq!(completed.assessment.verdict, airstrike_model::Verdict::Pass);
    let attempts = &completed.jobs[0].trials[0].attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].observations.len(), 1);
    Ok(())
}
