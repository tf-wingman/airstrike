mod common;

use airstrike_model::{
    Attempt, Incident, IncidentStatus, LogEntry, Observation, Run, RunSummary, SaveDefinition,
    State, digest,
};
use airstrike_storage::{Command, Error};
use chrono::Utc;
use std::collections::HashSet;
use uuid::Uuid;

fn fresh(run: &Run) -> Run {
    let mut next = run.clone();
    next.id = Uuid::now_v7();
    next.jobs[0].id = Uuid::now_v7();
    next.jobs[0].trials[0].id = Uuid::now_v7();
    next.jobs[0].trials[0].attempts[0].id = Uuid::now_v7();
    next
}

#[tokio::test]
async fn history_pages_survive_new_launches_and_never_cross_target_boundaries() -> anyhow::Result<()>
{
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let first = common::run(&store, &actor, &target).await?;
    let insert = async || {
        let run = fresh(&first);
        let cmd = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
        scope.create_run(&cmd, target.revision, &run).await
    };
    let second = insert().await?;
    let third = insert().await?;
    let recent = scope.runs_page(2, None).await?;
    assert_eq!([recent[0].id, recent[1].id], [third.id, second.id]);
    assert_eq!(scope.run_summary(second.id).await?, recent[1]);
    insert().await?;
    let older = scope.runs_page(2, Some(second.id)).await?;
    assert_eq!(older, vec![scope.run_summary(first.id).await?]);
    assert!(scope.runs_page(2, Some(first.id)).await?.is_empty());
    let other = common::target(&store, &actor).await?;
    let elsewhere = store.scope(actor.id, other.id);
    assert!(matches!(
        elsewhere.run_summary(second.id).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        elsewhere.runs_page(2, Some(second.id)).await,
        Err(Error::NotFound)
    ));
    for limit in [0, 201] {
        assert!(matches!(
            scope.runs_page(limit, None).await,
            Err(Error::Invalid(_))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn dispatch_rechecks_ownership_and_control_after_admission() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    assert_eq!(scope.run_status(run.id).await?, State::Running);
    assert_eq!(
        scope.open_runs().await?,
        vec![scope.run_summary(run.id).await?]
    );
    let other = common::target(&store, &actor).await?;
    assert!(matches!(
        store.scope(actor.id, other.id).run_status(run.id).await,
        Err(Error::NotFound)
    ));
    let job = &run.jobs[0];
    let attempt = job.trials[0].attempts[0].id;
    assert!(matches!(
        scope.dispatchable(run.id, job.id, attempt).await,
        Err(Error::Forbidden)
    ));
    let lease = scope.acquire_lease(Uuid::now_v7(), 60).await?.unwrap();
    let scheduler = scope.with_lease(lease);
    let check = || scheduler.dispatchable(run.id, job.id, attempt);
    assert!(check().await?);
    assert!(
        !scheduler
            .dispatchable(run.id, job.id, Uuid::now_v7())
            .await?
    );
    scope
        .update_run(run.id, None, |run| {
            run.status = State::Stopping;
            run.jobs[0].status = State::Stopping;
            run.jobs[0].trials[0].attempts[0].status = State::Stopping;
            Ok(None)
        })
        .await?;
    assert!(check().await?);
    scope
        .update_run(run.id, None, |run| {
            run.status = State::Aborting;
            Ok(None)
        })
        .await?;
    assert!(!check().await?);
    assert_eq!(scope.run_status(run.id).await?, State::Aborting);
    assert_eq!(scope.open_runs().await?[0].status, State::Aborting);
    scheduler.release_lease().await?;
    assert!(matches!(check().await, Err(Error::Conflict(_))));
    Ok(())
}

#[tokio::test]
async fn resolved_quarantines_release_only_the_verified_jobs() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let first = common::run(&store, &actor, &target).await?;
    let mut held = fresh(&first);
    let mut second = held.plan.assignments[0].clone();
    second.key = "second".into();
    let mut job = fresh(&first).jobs.remove(0);
    job.assignment_key = second.key.clone();
    held.jobs.push(job);
    held.plan.assignments.push(second);
    held.plan.digest.clear();
    held.plan.digest = digest(&held.plan);
    let quarantine = |job: &mut airstrike_model::Job| {
        job.quarantined = true;
        job.status = State::Error;
        job.trials[0].attempts[0].status = State::Error;
    };
    quarantine(&mut held.jobs[0]);
    let start = Command::new("runs", Uuid::now_v7(), &held.plan.digest)?;
    scope.create_run(&start, target.revision, &held).await?;
    // Only the second job changes. Its database projection must retain the
    // claim after the first job is released and the run becomes terminal.
    let held = scope
        .update_run(held.id, None, |run| {
            quarantine(&mut run.jobs[1]);
            Ok(None)
        })
        .await?;
    let verified = |job_id| Incident {
        id: Uuid::now_v7(),
        target_id: target.id,
        revision: 1,
        run_id: held.id,
        job_id,
        status: IncidentStatus::Resolved,
        resolution: "Verified restoration".into(),
        ..Default::default()
    };
    scope.create_incident(&verified(None)).await?;
    assert_eq!(scope.active_run(held.id).await?, held);
    let snapshot = scope.scheduler_snapshot().await?;
    assert!(snapshot[0].1.is_empty());
    assert_eq!(
        snapshot[1].1,
        HashSet::from([held.jobs[0].id, held.jobs[1].id])
    );
    let other = common::target(&store, &actor).await?;
    assert!(
        store
            .scope(actor.id, other.id)
            .scheduler_snapshot()
            .await?
            .is_empty()
    );
    scope
        .create_incident(&verified(Some(held.jobs[0].id)))
        .await?;
    let released = scope.scheduler_snapshot().await?;
    assert_eq!(released[1].0, snapshot[1].0);
    assert_eq!(released[1].1, HashSet::from([held.jobs[1].id]));

    let lease = scope.acquire_lease(Uuid::now_v7(), 60).await?.unwrap();
    let scheduler = scope.with_lease(lease);
    let projected = scheduler
        .update_run(held.id, None, |run| {
            assert!(!run.jobs[0].quarantined);
            assert!(run.jobs[1].quarantined);
            run.status = State::Error;
            run.finished_at = Some(Utc::now());
            Ok(None)
        })
        .await?;
    assert_eq!(scheduler.active_run(held.id).await?, projected);
    let historical = scope.run(held.id).await?;
    assert!(historical.jobs.iter().all(|job| job.quarantined));
    assert_eq!(
        scope.work().await?,
        [RunSummary::from(&first), RunSummary::from(&historical)]
    );

    scope
        .create_incident(&verified(Some(held.jobs[1].id)))
        .await?;
    assert_eq!(scope.work().await?, [RunSummary::from(&first)]);
    assert!(
        scope
            .active_run(held.id)
            .await?
            .jobs
            .iter()
            .all(|job| !job.quarantined)
    );
    assert_eq!(scope.run(held.id).await?, historical);
    scheduler.release_lease().await?;
    assert!(matches!(
        scheduler
            .update_run(first.id, None, |_| panic!("stale lease was admitted"))
            .await,
        Err(Error::Conflict(_))
    ));
    Ok(())
}

#[tokio::test]
async fn launches_are_atomic_replayable_and_target_scoped() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let first = common::run(&store, &actor, &target).await?;
    let other = common::target(&store, &actor).await?;
    let second_scope = store.scope(actor.id, other.id);
    assert!(matches!(
        second_scope.run(first.id).await,
        Err(Error::NotFound)
    ));
    let key = Uuid::now_v7();
    let start = Command::new("runs", key, &first.plan.digest)?;
    let second = fresh(&first);
    assert!(matches!(
        second_scope
            .create_run(&start, other.revision, &second)
            .await,
        Err(Error::NotFound)
    ));
    assert!(second_scope.runs().await?.is_empty());

    let mut missing = second.clone();
    missing.jobs[0].trials.clear();
    assert!(matches!(
        scope.create_run(&start, target.revision, &missing).await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        scope
            .update_run(first.id, None, |run| {
                let mut extra = second.jobs[0].trials[0].clone();
                extra.ordinal = 2;
                run.jobs[0].trials.push(extra);
                Ok(None)
            })
            .await,
        Err(Error::Invalid(_))
    ));

    // The attempt projection fails after the plan and run are written.
    // Nothing should leak from the transaction, including its command key.
    let mut bad = second.clone();
    bad.jobs[0].trials[0].attempts[0].id = first.jobs[0].trials[0].attempts[0].id;
    assert!(matches!(
        scope.create_run(&start, target.revision, &bad).await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(scope.run(second.id).await, Err(Error::NotFound)));
    let (a, b) = tokio::join!(
        scope.create_run(&start, target.revision, &second),
        scope.create_run(&start, target.revision, &second)
    );
    assert_eq!(a?, second);
    assert_eq!(b?, second);
    assert_eq!(scope.run(second.id).await?, second);
    let collision = Command::new("runs", key, &"different")?;
    assert!(matches!(
        scope.create_run(&collision, target.revision, &second).await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        scope.runs().await?,
        [RunSummary::from(&second), RunSummary::from(&first)]
    );
    Ok(())
}

#[tokio::test]
async fn stale_or_conflicting_plans_require_a_new_preview() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let original = common::run(&store, &actor, &target).await?;
    let start = Command::new("runs", Uuid::now_v7(), &original.plan.digest)?;
    let mut changed = fresh(&original);
    changed.plan.scope.seed += 1;
    assert!(matches!(
        scope.create_run(&start, target.revision, &changed).await,
        Err(Error::Conflict(_))
    ));
    let save = SaveDefinition {
        revision: target.revision,
        definition: original.plan.definition.clone(),
        reason: "Reconfirm current declarations".into(),
    };
    let edit = Command::new("definition", Uuid::now_v7(), &save)?;
    let current = scope.save_definition(&edit, &save).await?;
    assert!(matches!(
        scope
            .create_run(&start, target.revision, &fresh(&original))
            .await,
        Err(Error::Conflict(_))
    ));
    // A caller cannot relabel a stale parent as a replay of the new revision.
    changed.plan.revision = current.target.revision;
    changed.parent_run_id = Some(original.id);
    assert!(matches!(
        scope
            .update_run(original.id, None, |_| Ok(Some(changed)))
            .await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(scope.runs().await?, [RunSummary::from(&original)]);
    assert_eq!(scope.run(original.id).await?, original);
    Ok(())
}

#[tokio::test]
async fn competing_controls_serialize_and_replay_without_reapplying() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let transition = |state| {
        move |current: &mut Run| {
            if current.revision != 1 {
                return Err(Error::Conflict("Stale control".into()));
            }
            current.status = state;
            Ok(None)
        }
    };
    let stop = Command::new("control", Uuid::now_v7(), &"stop")?;
    let abort = Command::new("control", Uuid::now_v7(), &"abort")?;
    let (stopping, aborting) = tokio::join!(
        scope.update_run(run.id, Some(&stop), transition(State::Stopping)),
        scope.update_run(run.id, Some(&abort), transition(State::Aborting)),
    );
    let (cmd, result) = match (stopping, aborting) {
        (Ok(r), Err(Error::Conflict(_))) => (&stop, r),
        (Err(Error::Conflict(_)), Ok(r)) => (&abort, r),
        other => panic!("expected exactly one successful control, got {other:?}"),
    };
    assert_eq!(result.revision, 2);
    assert_eq!(
        scope
            .update_run(run.id, Some(cmd), |_| panic!("control replayed"))
            .await?,
        result
    );
    assert_eq!(scope.update_run(run.id, None, |_| Ok(None)).await?, result);
    assert_eq!(scope.runs().await?, [RunSummary::from(&result)]);
    let events = scope.events(0, 100).await?;
    let changes: Vec<_> = events
        .entries
        .iter()
        .filter(|e| e.run_id == Some(run.id))
        .map(|e| e.kind.as_str())
        .collect();
    assert_eq!(changes, ["run.created", "run.updated"]);
    Ok(())
}

#[tokio::test]
async fn retries_append_attempts_and_reruns_preserve_the_original() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let original = common::run(&store, &actor, &target).await?;
    let retry_id = Uuid::now_v7();
    let run = scope
        .update_run(original.id, None, |run| {
            let attempts = &mut run.jobs[0].trials[0].attempts;
            attempts[0].status = State::Error;
            attempts[0].finished_at = Some(Utc::now());
            attempts[0].observations.push(Observation {
                step: "setup".into(),
                ..Default::default()
            });
            attempts.push(Attempt {
                id: retry_id,
                ordinal: 2,
                status: State::Running,
                started_at: Utc::now(),
                ..Default::default()
            });
            run.revision += 1;
            Ok(None)
        })
        .await?;
    assert_eq!(run.revision, 2);
    // A real foreign key ties logs to the newly added attempt.
    scope
        .append_logs(
            run.id,
            &[LogEntry {
                run_id: run.id,
                job_id: Some(run.jobs[0].id),
                attempt_id: Some(retry_id),
                source: "worker".into(),
                level: "info".into(),
                message: "retry".into(),
                observed_at: Utc::now(),
                ..Default::default()
            }],
        )
        .await?;
    assert!(matches!(
        scope
            .update_run(run.id, None, |run| {
                run.jobs[0].trials[0].attempts[0].observations.clear();
                Ok(None)
            })
            .await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        scope
            .update_run(run.id, None, |run| {
                run.plan.scope.seed += 1;
                Ok(None)
            })
            .await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(scope.run(run.id).await?, run);

    let finished = scope
        .update_run(run.id, None, |run| {
            run.status = State::Finished;
            run.finished_at = Some(Utc::now());
            run.jobs[0].status = State::Finished;
            run.jobs[0].trials[0].attempts[1].status = State::Finished;
            Ok(None)
        })
        .await?;
    assert!(matches!(
        scope
            .update_run(run.id, None, |run| {
                run.status = State::Running;
                Ok(None)
            })
            .await,
        Err(Error::Conflict(_))
    ));
    let mut next = fresh(&original);
    next.parent_run_id = Some(run.id);
    let retry = Command::new("control", Uuid::now_v7(), &"rerun")?;
    let linked = scope
        .update_run(run.id, Some(&retry), |_| Ok(Some(next.clone())))
        .await?;
    assert_eq!(linked, next);
    assert_eq!(
        scope
            .update_run(run.id, Some(&retry), |_| panic!("duplicate rerun"))
            .await?,
        next
    );
    assert_eq!(scope.run(run.id).await?, finished);
    assert_eq!(
        scope.runs().await?,
        [RunSummary::from(&next), RunSummary::from(&finished)]
    );
    Ok(())
}
