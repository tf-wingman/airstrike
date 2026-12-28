//! Measure a complete multi-slot launch against the real worker journal and
//! PostgreSQL. Assertions focus on execution identities and durable transitions.

use super::*;
use airstrike_model::Verdict;
use std::{collections::HashSet, time::Duration};

async fn matrix(count: usize, slots: usize) -> anyhow::Result<Option<Fixture>> {
    let cases: Vec<_> = (0..count)
        .map(|i| {
            json!({
                "key":format!("case-{i}"),
                "steps":[{"key":"probe", "action":"fetch", "behaviors":["ready"],
                    "task":{"kind":"echo", "text":"ready"}}]
            })
        })
        .collect();
    let definition = json!({
        "hosts":[{"key":"test", "binding":"local", "test":true, "parallelism":slots}],
        "actions":[{"key":"fetch"}],
        "behaviors":[{"key":"ready", "action":"fetch",
            "check":{"field":"stdout", "value":"ready"}}],
        "cases": cases
    });
    launch_profiles(definition, [("local", WorkerProfile::default())]).await
}

async fn perform_batch<'a>(
    runtime: &Runtime,
    scope: &Scope,
    plan: &Plan,
    batch: &'a [Work],
) -> Result<Vec<(&'a Work, Observation)>> {
    let mut ready = Vec::new();
    for work in batch {
        let obs = runtime
            .perform(scope, plan, work, CancellationToken::new())
            .await?;
        ready.push((work, obs));
    }
    Ok(ready)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_echoes_commit_each_identity_once() -> anyhow::Result<()> {
    let Some(f) = matrix(64, 8).await? else {
        return Ok(());
    };
    let start = std::time::Instant::now();
    f.dispatcher.spawn(f.scope.clone());
    tokio::time::timeout(Duration::from_secs(60), async {
        while !f.scope.work().await?.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Result::Ok(())
    })
    .await??;
    f.dispatcher.shutdown().await;
    let run = f.scope.run(f.run.id).await?;
    eprintln!(
        "64 cases on 8 slots took {:?} and {} revisions",
        start.elapsed(),
        run.revision
    );
    assert_eq!(run.jobs.len(), 64);
    assert_eq!(run.assessment.verdict, Verdict::Pass);
    let mut attempts = HashSet::new();
    for job in &run.jobs {
        assert_eq!(job.status, State::Finished);
        let trial = &job.trials[0];
        assert_eq!(trial.attempts.len(), 1);
        let attempt = &trial.attempts[0];
        assert!(attempts.insert(attempt.id));
        assert_eq!(attempt.observations.len(), 1);
        assert_eq!(attempt.observations[0].stdout, "ready");
    }
    Ok(())
}

#[tokio::test]
async fn a_single_admission_commit_respects_capacity_and_rejects_a_stale_lease()
-> anyhow::Result<()> {
    let Some(f) = matrix(5, 3).await? else {
        return Ok(());
    };
    let runtime = &f.dispatcher.runtime;
    let stale = f.lease().await?;
    let mut jobs = roster::Roster::restore(&stale, runtime).await?;
    stale.release_lease().await?;
    assert!(jobs.admit_batch(&stale, 0, 5).await.is_err());
    assert_eq!(f.scope.run(f.run.id).await?, f.run);
    let scope = f.lease().await?;
    let (batch, _) = jobs.admit_batch(&scope, 0, 5).await?.unwrap();
    let persisted = scope.run(f.run.id).await?;
    assert_eq!(persisted.revision, f.run.revision + 1);
    assert_eq!(batch.len(), 3);
    assert_eq!(execution::pending(&persisted).unwrap(), batch);
    assert!(jobs.admit_batch(&scope, 0, 5).await?.is_none());
    scope.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn recovered_receipts_share_one_commit_with_distinct_log_identities() -> anyhow::Result<()> {
    let Some(f) = matrix(3, 3).await? else {
        return Ok(());
    };
    let runtime = &f.dispatcher.runtime;
    let scope = f.lease().await?;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let (batch, plan) = jobs.admit_batch(&scope, 0, 3).await?.unwrap();
    let ready = perform_batch(runtime, &scope, &plan, &batch).await?;
    let admitted = scope.run(f.run.id).await?;
    scope.release_lease().await?;
    let next = f.lease().await?;
    assert!(jobs.record_ready(runtime, &scope, ready).await.is_err());
    assert_eq!(next.run(f.run.id).await?, admitted);
    roster::Roster::restore(&next, runtime).await?;
    let run = next.run(f.run.id).await?;
    assert_eq!(run.revision, admitted.revision + 1);
    assert_eq!(run.assessment.verdict, Verdict::Pass);
    let logs = next.logs(run.id, None, None, 0, 100).await?;
    let recorded: Vec<_> = logs
        .entries
        .iter()
        .filter(|entry| entry.source == "executor" && entry.message.starts_with("Recorded "))
        .map(|entry| entry.attempt_id.unwrap())
        .collect();
    assert_eq!(
        recorded,
        batch.iter().map(|w| w.attempt_id).collect::<Vec<_>>()
    );
    next.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn controls_committed_while_receipts_are_pending_win_the_batch_race() -> anyhow::Result<()> {
    for command in [CommandKind::Stop, CommandKind::Abort] {
        let Some(f) = matrix(4, 2).await? else {
            return Ok(());
        };
        let runtime = &f.dispatcher.runtime;
        let scope = f.lease().await?;
        let mut jobs = roster::Roster::restore(&scope, runtime).await?;
        let (batch, plan) = jobs.admit_batch(&scope, 0, 2).await?.unwrap();
        let ready = perform_batch(runtime, &scope, &plan, &batch).await?;
        let control = f.apply_control(command).await?;
        jobs.record_ready(runtime, &scope, ready).await?;
        let run = scope.run(f.run.id).await?;
        assert_eq!(run.revision, control.revision + 1);
        assert!(jobs.candidates().is_empty());
        for (work, job) in batch.iter().zip(&run.jobs) {
            let attempt = &job.trials[0].attempts[0];
            assert_eq!(work.attempt_id, attempt.id);
            assert_eq!(attempt.observations.len(), 1);
            assert_eq!(attempt.observations[0].stdout, "ready");
        }
        assert!(
            run.jobs[2..]
                .iter()
                .all(|j| j.trials[0].attempts.is_empty())
        );
        if command == CommandKind::Stop {
            assert_eq!(run.status, State::Stopped);
            f.apply_control(CommandKind::Resume).await?;
            assert!(jobs.refresh(&scope, &Default::default()).await?);
            let (resumed, _) = jobs.admit_batch(&scope, 0, 2).await?.unwrap();
            assert_eq!(resumed.len(), 2);
            for (work, job) in resumed.iter().zip(&run.jobs[2..]) {
                assert_eq!(work.job_id, job.id);
            }
        } else {
            assert_eq!(run.status, State::Aborted);
            assert!(run.jobs.iter().all(|j| j.status == State::Aborted));
        }
        scope.release_lease().await?;
    }
    Ok(())
}

#[tokio::test]
async fn spill_closes_admission_and_keeps_each_receipt_and_incident_scoped() -> anyhow::Result<()> {
    let Some(f) = matrix(4, 3).await? else {
        return Ok(());
    };
    let runtime = &f.dispatcher.runtime;
    let scope = f.lease().await?;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let (batch, plan) = jobs.admit_batch(&scope, 0, 3).await?.unwrap();
    let admitted = scope.run(f.run.id).await?;
    let mut ready = perform_batch(runtime, &scope, &plan, &batch).await?;
    let late = ready.pop().unwrap();
    let originals = [ready[1].1.clone(), late.1.clone()];
    let limit = serde_json::to_vec(&ready[0].1)?.len();
    let mut ledger = ledger::Ledger::default();
    let cutoff = ledger
        .record_many(runtime, &scope, &admitted, ready, limit)
        .await?;
    assert_eq!(cutoff.revision, admitted.revision + 1);
    assert_eq!(cutoff.jobs[0].status, State::Finished);
    assert_eq!(cutoff.jobs[1].status, State::Error);
    assert_eq!(cutoff.jobs[2].status, State::Stopping);
    assert_eq!(cutoff.jobs[3].status, State::Blocked);
    assert!(cutoff.jobs[3].trials[0].attempts.is_empty());
    assert!(jobs.refresh(&scope, &Default::default()).await?);
    assert!(jobs.candidates().is_empty());

    let run = ledger
        .record_many(runtime, &scope, &cutoff, vec![late], limit)
        .await?;
    assert_eq!(run.status, State::Error);
    let incidents = scope.incidents().await?;
    assert_eq!(incidents.len(), 2);
    for (index, original) in (1..=2).zip(originals) {
        let job = &run.jobs[index];
        assert!(
            incidents
                .iter()
                .any(|i| i.run_id == run.id && i.job_id == Some(job.id))
        );
        let obs = &job.trials[0].attempts[0].observations[0];
        assert_eq!(obs.state, ObservationState::Error);
        assert_eq!(obs.message, budget::EXHAUSTED);
        assert!(obs.stdout.is_empty());
        assert_eq!(obs.files.len(), 1);
        let work = &batch[index];
        let file = runtime
            .artifacts
            .get_step(&scope, work, &work.step.key, &obs.files[0])
            .await?;
        assert_eq!(serde_json::from_slice::<Observation>(&file.data)?, original);
    }
    scope.release_lease().await?;
    Ok(())
}

#[tokio::test]
async fn interleaved_completions_advance_each_run_by_one_revision() -> anyhow::Result<()> {
    let Some(f) = matrix(2, 4).await? else {
        return Ok(());
    };
    let run = execution::create(f.run.plan.clone(), "second").map_err(anyhow::Error::msg)?;
    let command = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    f.scope
        .create_run(&command, run.plan.revision, &run)
        .await?;
    let runtime = &f.dispatcher.runtime;
    let scope = f.lease().await?;
    let mut jobs = roster::Roster::restore(&scope, runtime).await?;
    let mut pending = Vec::new();
    for index in jobs.candidates() {
        let (items, plan) = jobs.admit_batch(&scope, index, 4).await?.unwrap();
        assert_eq!(items.len(), 2);
        pending.extend(items.into_iter().map(|work| (work, Arc::clone(&plan))));
    }
    let mut ready = Vec::new();
    for index in [2, 1, 3, 0] {
        let (work, plan) = &pending[index];
        let obs = runtime
            .perform(&scope, plan, work, CancellationToken::new())
            .await?;
        ready.push((work, obs));
    }
    jobs.record_ready(runtime, &scope, ready).await?;
    for initial in [&f.run, &run] {
        let finished = scope.run(initial.id).await?;
        assert_eq!(finished.revision, initial.revision + 2);
        assert_eq!(finished.assessment.verdict, Verdict::Pass);
    }
    scope.release_lease().await?;
    Ok(())
}
