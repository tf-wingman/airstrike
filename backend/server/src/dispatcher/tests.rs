//! Exercise the real lease, journal and PostgreSQL routes on an opt-in
//! disposable cluster. Use the storage suite's explicit test URL guard.

use super::*;
use airstrike_core::{execution, planner};
use airstrike_model::{CommandKind, Control, ObservationState, Run, SaveDefinition, State};
use airstrike_storage::Command;
use airstrike_workers::WorkerProfile;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::storage_test as common;

mod batches;
mod preparation;

struct Fixture {
    store: airstrike_storage::Store,
    _root: tempfile::TempDir,
    dispatcher: Dispatcher,
    scope: Scope,
    run: Run,
}

async fn launch(delay_ms: u32, count: usize) -> anyhow::Result<Option<Fixture>> {
    let steps = (0..count).map(|index| json!({
        "key": format!("echo-{index}"), "action":"say", "behaviors":["ready"],
        "task":{"kind":"echo", "text":"ready", "delay_ms": if index == 0 {delay_ms} else {0}}
    })).collect();
    launch_steps(steps, Vec::new()).await
}

async fn launch_steps(
    steps: Vec<serde_json::Value>,
    allowed_origins: Vec<String>,
) -> anyhow::Result<Option<Fixture>> {
    let profile = WorkerProfile {
        allowed_origins,
        ..Default::default()
    };
    let definition = json!({
        "hosts": [{"key":"test", "name":"Test", "binding":"local", "test":true}],
        "actions": [{"key":"say", "name":"Say"}],
        "behaviors": [{"key":"ready", "name":"Ready", "action":"say",
            "check":{"field":"stdout", "value":"ready"}}],
        "cases": [{"key":"smoke", "name":"Smoke", "steps":steps}]
    });
    launch_profiles(definition, [("local", profile)]).await
}

async fn launch_profiles(
    definition: serde_json::Value,
    profiles: impl IntoIterator<Item = (&'static str, WorkerProfile)>,
) -> anyhow::Result<Option<Fixture>> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(None);
    };
    let root = tempfile::tempdir()?;
    let mut identities = BTreeMap::new();
    let mut workers = BTreeMap::new();
    let mut bindings = Vec::new();
    for (key, mut profile) in profiles {
        profile.identity = Uuid::now_v7().to_string();
        identities.insert(key.to_owned(), profile.identity.clone());
        let worker = Worker::new(profile, root.path().join(key))?;
        bindings.push(worker.binding(key));
        workers.insert(key.to_owned(), worker);
    }
    let store = store.with_bindings(identities);
    let scope = store.scope(actor.id, target.id);
    let dispatcher = Dispatcher::new(
        Arc::new(workers),
        ArtifactStore::new(root.path().join("objects"))?,
        Agents::new(Default::default(), Default::default()),
    );
    let save = SaveDefinition {
        revision: target.revision,
        reason: "Exercise the dispatcher".into(),
        definition: serde_json::from_value(definition)?,
    };
    let command = Command::new("definition", Uuid::now_v7(), &save)?;
    let detail = scope.save_definition(&command, &save).await?;
    let plan = planner::compile_with_bindings(&detail, &Default::default(), &bindings)
        .map_err(anyhow::Error::msg)?;
    let run = execution::create(plan, &actor.name).map_err(anyhow::Error::msg)?;
    let command = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    let run = scope.create_run(&command, run.plan.revision, &run).await?;
    Ok(Some(Fixture {
        store,
        _root: root,
        dispatcher,
        scope,
        run,
    }))
}

impl Fixture {
    async fn lease(&self) -> Result<Scope> {
        let lease = self
            .scope
            .acquire_lease(Uuid::now_v7(), LEASE_SECONDS)
            .await?
            .unwrap();
        Ok(self.scope.with_lease(lease))
    }

    async fn admit(&self) -> Result<(Scope, Work)> {
        let scope = self.lease().await?;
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
async fn adaptive_post_uses_the_same_source_receipt_across_lease_takeover() -> anyhow::Result<()> {
    use axum::{Json, Router, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}", listener.local_addr()?);
    let steps = vec![
        json!({"key":"ask", "action":"say", "behaviors":["ready"],
            "task":{"kind":"http", "url":url}}),
        json!({"key":"reply", "action":"say", "behaviors":["ready"], "requires":["ask"],
            "task":{"kind":"http", "url":url, "method":"POST",
                "body":json!({"message":"{{step:ask.stdout}}"}).to_string()}}),
    ];
    let Some(f) = launch_steps(steps, vec![url]).await? else {
        return Ok(());
    };
    let count = Arc::new(AtomicUsize::new(0));
    let posts = Arc::clone(&count);
    let post = move |Json(body): Json<serde_json::Value>| async move {
        posts.fetch_add(1, Ordering::SeqCst);
        if body == json!({"message":"ready"}) {
            "ready"
        } else {
            "incorrect input"
        }
    };
    let app = Router::new().route("/", get(|| async { "ready" }).post(post));
    let server = tokio::spawn(async move { axum::serve(listener, app).await });

    let runtime = &f.dispatcher.runtime;
    let scope = f.lease().await?;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let (ask, plan) = jobs.admit(&scope).await?.unwrap();
    let first = runtime
        .perform(&scope, &plan, &ask, CancellationToken::new())
        .await?;
    jobs.record(runtime, &scope, &ask, first).await?;
    let (reply, plan) = jobs.admit(&scope).await?.unwrap();
    assert_eq!(reply.outputs["ask"], "ready");
    let mut invalid = reply.clone();
    invalid.outputs.clear();
    let blocked = runtime
        .perform(&scope, &plan, &invalid, CancellationToken::new())
        .await?;
    assert_eq!(blocked.state, ObservationState::Blocked);
    assert_eq!(count.load(Ordering::SeqCst), 0);
    let second = runtime
        .perform(&scope, &plan, &reply, CancellationToken::new())
        .await?;
    assert_eq!(second.stdout, "ready");
    scope.release_lease().await?;

    // A replacement supervisor must recover the POST receipt before admission.
    let next = f.lease().await?;
    let mut recovered = roster::Roster::restore(&next, runtime).await?;
    assert!(recovered.admit(&next).await?.is_none());
    let run = next.run(f.run.id).await?;
    assert_eq!(run.assessment.verdict, airstrike_model::Verdict::Pass);
    let recovered = &run.jobs[0].trials[0].attempts[0].observations[1];
    assert_eq!(recovered.step, second.step);
    assert_eq!(recovered.stdout, second.stdout);
    assert_eq!(recovered.http_status, second.http_status);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    next.release_lease().await?;
    server.abort();
    let _ = server.await;
    Ok(())
}

#[tokio::test]
async fn only_a_current_lease_can_invoke_and_retrieve_a_step() -> anyhow::Result<()> {
    let Some(f) = launch(0, 1).await? else {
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
async fn a_lost_reply_recovers_only_an_authorized_existing_receipt() -> anyhow::Result<()> {
    use airstrike_workers::{Outcome, OutcomeState};
    let Some(f) = launch(0, 1).await? else {
        return Ok(());
    };
    let (scope, work) = f.admit().await?;
    let runtime = &f.dispatcher.runtime;
    let plan = &f.run.plan;
    let request = Request::prepare(plan, &work, &runtime.workers, &runtime.grants)
        .map_err(anyhow::Error::msg)?;
    let lost = Outcome::uncertain("Reply interrupted");
    let reconcile = |outcome| request.reconcile_reply(&scope, &runtime.artifacts, outcome);
    assert_eq!(reconcile(lost.clone()).await, lost);
    assert!(request.lookup(vec![]).await.is_none());
    let original = runtime
        .perform(&scope, plan, &work, CancellationToken::new())
        .await?;
    let recovered = reconcile(lost.clone()).await;
    assert_eq!(recovered.state, OutcomeState::Completed);
    assert_eq!(recovered.stdout, original.stdout);
    assert!(recovered.message.contains("Live log incomplete"));
    let failed = Outcome::error("Confirmed failure");
    assert_eq!(reconcile(failed.clone()).await, failed);
    scope.release_lease().await?;
    assert_eq!(reconcile(lost.clone()).await, lost);
    Ok(())
}

#[tokio::test]
async fn takeover_reconciles_only_verified_receipts_and_quarantines_the_rest() -> anyhow::Result<()>
{
    use airstrike_model::Verdict;
    for known in [false, true] {
        let Some(f) = launch(0, 1).await? else {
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
async fn owner_release_refreshes_a_cached_quarantine_and_survives_restart() -> anyhow::Result<()> {
    use crate::incidents::Incidents;
    use airstrike_model::{IncidentAction, IncidentCommand};

    let Some(f) = launch(0, 1).await? else {
        return Ok(());
    };
    let (old, lost) = f.admit().await?;
    old.release_lease().await?;
    let service = Incidents::new(
        f.dispatcher.runtime.agents.clone(),
        f.dispatcher.runtime.workers.clone(),
    );
    let peer = f.peer().with_incidents(service.clone());
    let runtime = &peer.runtime;
    let scope = f.lease().await?;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    assert!(!jobs.refresh(&scope, &Default::default()).await?);
    let historical = scope.run(f.run.id).await?;
    assert!(historical.jobs[0].quarantined);
    let incident = scope.incidents().await?.remove(0);
    assert_eq!(incident.job_id, Some(lost.job_id));
    assert_eq!(incident.actions.len(), 1);
    assert_eq!(incident.actions[0].actor, "Executor");
    let action = IncidentAction {
        command: IncidentCommand::Resolve,
        revision: incident.revision,
        note: "Verified the original worker stopped and the Host is ready.".into(),
    };
    let command = Command::new("action", Uuid::now_v7(), &action)?;
    service
        .apply(f.scope.clone(), "owner", incident.id, &command, action)
        .await?;
    service.shutdown().await;
    assert!(jobs.refresh(&scope, &Default::default()).await?);
    assert!(!jobs.refresh(&scope, &Default::default()).await?);
    assert_eq!(scope.run(f.run.id).await?, historical);
    scope.release_lease().await?;

    let run = execution::create(f.run.plan.clone(), "owner").map_err(anyhow::Error::msg)?;
    let launch = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    f.scope.create_run(&launch, run.plan.revision, &run).await?;
    let next = f.lease().await?;
    let mut restored = roster::Roster::restore(&next, runtime).await?;
    let (work, plan) = restored.admit(&next).await?.unwrap();
    assert_eq!(work.run_id, run.id);
    let obs = runtime
        .perform(&next, &plan, &work, CancellationToken::new())
        .await?;
    restored.record(runtime, &next, &work, obs).await?;
    assert!(next.work().await?.is_empty());
    next.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn roster_commits_intent_before_dispatch_and_settles_once() -> anyhow::Result<()> {
    let Some(f) = launch(0, 1).await? else {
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
    assert_eq!(
        execution::pending(&persisted).unwrap(),
        std::slice::from_ref(&work)
    );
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
async fn changed_binding_grants_block_a_queued_launch_before_worker_contact() -> anyhow::Result<()>
{
    let Some(f) = launch(0, 1).await? else {
        return Ok(());
    };
    let peer = f
        .peer()
        .with_grants(Arc::new(BTreeMap::from([("local".into(), Uuid::now_v7())])));
    peer.spawn(f.scope.clone());
    let run = f.wait_for(State::Blocked).await?;
    peer.shutdown().await;
    let job = &run.jobs[0];
    let attempt = &job.trials[0].attempts[0];
    let receipt = &attempt.observations[0];
    assert_eq!(receipt.state, ObservationState::Blocked);
    assert!(receipt.message.contains("unavailable to this Target"));
    let log = f
        .scope
        .logs(run.id, Some(job.id), Some(attempt.id), 0, 20)
        .await?;
    assert!(log.entries.iter().all(|entry| entry.source == "executor"
        && !entry.message.starts_with("Checking Host")
        && !entry.message.starts_with("Dispatching")));
    let incidents = f.scope.incidents().await?;
    assert_eq!(incidents.len(), 1);
    assert_eq!(incidents[0].job_id, Some(job.id));
    Ok(())
}

#[tokio::test]
async fn a_second_run_waits_for_the_first_to_release_the_only_host_slot() -> anyhow::Result<()> {
    let Some(f) = launch(0, 1).await? else {
        return Ok(());
    };
    let run = execution::create(f.run.plan.clone(), "second").map_err(anyhow::Error::msg)?;
    let command = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    let second = f
        .scope
        .create_run(&command, run.plan.revision, &run)
        .await?;
    let scope = f.lease().await?;
    let runtime = &f.dispatcher.runtime;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let (first, plan) = jobs.admit(&scope).await?.unwrap();
    assert_eq!(first.run_id, f.run.id);
    assert!(jobs.admit(&scope).await?.is_none());
    let waiting = scope.run(second.id).await?;
    assert_eq!(waiting.status, State::Queued);
    assert!(waiting.jobs[0].trials[0].attempts.is_empty());
    let obs = runtime
        .perform(&scope, &plan, &first, CancellationToken::new())
        .await?;
    jobs.record(runtime, &scope, &first, obs).await?;
    let (next, plan) = jobs.admit(&scope).await?.unwrap();
    assert_eq!(next.run_id, second.id);
    assert_ne!(next.attempt_id, first.attempt_id);
    let obs = runtime
        .perform(&scope, &plan, &next, CancellationToken::new())
        .await?;
    jobs.record(runtime, &scope, &next, obs).await?;
    assert!(scope.work().await?.is_empty());
    scope.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn simultaneous_wakes_dispatch_one_terminal_receipt() -> anyhow::Result<()> {
    let Some(f) = launch(50, 1).await? else {
        return Ok(());
    };
    for _ in 0..8 {
        f.dispatcher.spawn(f.scope.clone());
    }
    let completed = f.wait_for(State::Finished).await?;
    f.dispatcher.shutdown().await;
    assert_eq!(completed.assessment.verdict, airstrike_model::Verdict::Pass);
    let attempts = &completed.jobs[0].trials[0].attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].observations.len(), 1);
    Ok(())
}

impl Fixture {
    async fn wait_for(&self, state: State) -> anyhow::Result<Run> {
        Ok(
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let run = self.scope.run(self.run.id).await?;
                    if run.status == state {
                        return Result::Ok(run);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await??,
        )
    }

    async fn control(&self, command: CommandKind) -> Result<Run> {
        let result = self.apply_control(command).await?;
        self.dispatcher.spawn(self.scope.clone());
        Ok(result)
    }

    async fn apply_control(&self, command: CommandKind) -> Result<Run> {
        self.scope
            .update_run(self.run.id, None, |current| {
                let request = Control {
                    command,
                    revision: current.revision,
                    ..Default::default()
                };
                execution::control(current, &request, "operator").map_err(Error::Invalid)
            })
            .await
    }
}

#[tokio::test]
async fn abort_interrupts_a_running_worker_and_closes_admission() -> anyhow::Result<()> {
    let Some(f) = launch(20_000, 2).await? else {
        return Ok(());
    };
    f.dispatcher.spawn(f.scope.clone());
    f.wait_for(State::Running).await?;
    f.control(CommandKind::Abort).await?;
    let run = f.wait_for(State::Aborted).await?;
    f.dispatcher.shutdown().await;
    let receipts = &run.jobs[0].trials[0].attempts[0].observations;
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].state, ObservationState::Aborted);
    assert!(f.scope.incidents().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn resume_retains_the_attempt_and_starts_at_the_next_step() -> anyhow::Result<()> {
    let Some(f) = launch(600, 2).await? else {
        return Ok(());
    };
    f.dispatcher.spawn(f.scope.clone());
    f.wait_for(State::Running).await?;
    f.control(CommandKind::Stop).await?;
    let paused = f.wait_for(State::Stopped).await?;
    let first = &paused.jobs[0].trials[0].attempts[0];
    assert_eq!(first.observations.len(), 1);
    f.control(CommandKind::Resume).await?;
    let run = f.wait_for(State::Finished).await?;
    f.dispatcher.shutdown().await;
    let last = &run.jobs[0].trials[0].attempts[0];
    assert_eq!(last.id, first.id);
    assert_eq!(last.observations.len(), 2);
    assert!(last.observations.starts_with(&first.observations));
    Ok(())
}

impl Fixture {
    /// Separate registry and lease holder, as on a second server process.
    fn peer(&self) -> Dispatcher {
        Dispatcher {
            wakeups: Arc::new(Wakeups::new()),
            runtime: self.dispatcher.runtime.clone(),
        }
    }
}

#[tokio::test]
async fn competing_supervisors_take_over_an_expired_lease_only_once() -> anyhow::Result<()> {
    let Some(f) = launch(100, 1).await? else {
        return Ok(());
    };
    let peer = f.peer();
    // Simulate another server exiting before it could reserve this job.
    let old = f.scope.acquire_lease(Uuid::now_v7(), 1).await?.unwrap();
    f.dispatcher.spawn(f.scope.clone());
    peer.spawn(f.scope.clone());
    let run = f.wait_for(State::Finished).await?;
    tokio::join!(peer.shutdown(), f.dispatcher.shutdown());
    let attempts = &run.jobs[0].trials[0].attempts;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].observations.len(), 1);
    assert!(
        f.scope
            .with_lease(old)
            .renew_lease(LEASE_SECONDS)
            .await
            .is_err()
    );
    assert!(f.scope.incidents().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_drains_the_current_step_and_restart_runs_only_the_remainder() -> anyhow::Result<()>
{
    let Some(f) = launch(600, 2).await? else {
        return Ok(());
    };
    f.dispatcher.spawn(f.scope.clone());
    f.wait_for(State::Running).await?;
    f.dispatcher.shutdown().await;
    let snapshot = f.scope.run(f.run.id).await?;
    let saved = &snapshot.jobs[0].trials[0].attempts[0];
    assert_eq!(saved.observations.len(), 1);
    assert_eq!(saved.observations[0].state, ObservationState::Completed);
    let peer = f.peer();
    peer.spawn(f.scope.clone());
    let completed = f.wait_for(State::Finished).await?;
    peer.shutdown().await;
    let attempt = &completed.jobs[0].trials[0].attempts[0];
    assert_eq!(attempt.id, saved.id);
    assert_eq!(attempt.observations.len(), 2);
    assert!(attempt.observations.starts_with(&saved.observations));
    Ok(())
}

#[tokio::test]
async fn a_wake_during_lease_acquisition_preempts_the_old_admission_pass() -> anyhow::Result<()> {
    let Some(f) = launch(0, 1).await? else {
        return Ok(());
    };
    let (tx, mut rx) = tokio::sync::watch::channel(f.scope.clone());
    let scope = f.lease().await?;
    tx.send_replace(f.scope.clone());
    assert!(f.dispatcher.runtime.hold(&scope, &mut rx).await?);
    assert!(rx.has_changed()?);
    assert_eq!(f.scope.run(f.run.id).await?.status, State::Queued);
    rx.borrow_and_update();
    let current = f.lease().await?;
    assert!(f.dispatcher.runtime.hold(&current, &mut rx).await?);
    assert_eq!(f.scope.run(f.run.id).await?.status, State::Finished);
    Ok(())
}

#[tokio::test]
async fn owner_wake_survives_revocation_of_the_current_scheduler_actor() -> anyhow::Result<()> {
    let Some(f) = launch(20_000, 1).await? else {
        return Ok(());
    };
    let operator = common::actor(&f.store).await?;
    let change = |role| Command::new("members", Uuid::now_v7(), &(operator.id, role));
    let role = Some(airstrike_model::Access::Operator);
    f.scope
        .change_membership(&change(role)?, operator.id, role)
        .await?;
    let assigned = f.store.scope(operator.id, f.scope.target_id());
    let lease = assigned.acquire_lease(Uuid::now_v7(), 3).await?.unwrap();
    let leased = assigned.with_lease(lease);
    let (tx, mut rx) = tokio::sync::watch::channel(assigned);
    let revoke = async {
        f.wait_for(State::Running).await?;
        f.scope
            .change_membership(&change(None)?, operator.id, None)
            .await?;
        tx.send(f.scope.clone())
            .map_err(|_| anyhow::anyhow!("lost scheduler"))?;
        anyhow::Ok(())
    };
    let (result, changed) = tokio::join!(f.dispatcher.runtime.hold(&leased, &mut rx), revoke);
    changed?;
    assert!(!result?, "owner must retry the lease");
    assert_eq!(rx.borrow().actor_id(), f.scope.actor_id());
    Ok(())
}
