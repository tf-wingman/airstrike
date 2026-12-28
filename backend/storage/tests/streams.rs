mod common;

use airstrike_model::LogEntry;
use airstrike_storage::Error;
use uuid::Uuid;

#[tokio::test]
async fn executor_pages_exclude_worker_streams_before_limiting_results() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let job = Some(run.jobs[0].id);
    let attempt = Some(run.jobs[0].trials[0].attempts[0].id);
    let entry = |source: &str, message: &str| LogEntry {
        run_id: run.id,
        job_id: job,
        attempt_id: attempt,
        source: source.into(),
        level: "info".into(),
        message: message.into(),
        ..Default::default()
    };
    scope
        .append_logs(
            run.id,
            &[
                entry("stdout", "private"),
                entry("executor", "Started"),
                entry("stderr", "private"),
                entry("executor", "Finished"),
                entry("worker", "private"),
            ],
        )
        .await?;
    let first = scope.executor_events(run.id, job, None, 0, 1).await?;
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].message, "Started");
    assert!(first.more);
    let last = scope
        .executor_events(run.id, job, attempt, first.next, 1)
        .await?;
    assert_eq!(last.entries.len(), 1);
    assert_eq!(last.entries[0].message, "Finished");
    assert!(!last.more);
    let missing = scope
        .executor_events(run.id, job, Some(Uuid::now_v7()), 0, 1)
        .await?;
    assert!(missing.entries.is_empty());
    let other = common::target(&store, &actor).await?;
    assert!(matches!(
        store
            .scope(actor.id, other.id)
            .executor_events(run.id, job, attempt, 0, 1)
            .await,
        Err(Error::NotFound)
    ));
    Ok(())
}

#[tokio::test]
async fn log_batches_preserve_order_filter_attempts_and_roll_back_together() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let job = run.jobs[0].id;
    let attempt = run.jobs[0].trials[0].attempts[0].id;
    let line = |message: &str| LogEntry {
        sequence: i64::MAX,
        run_id: run.id,
        job_id: Some(job),
        attempt_id: Some(attempt),
        source: "stdout".into(),
        level: "info".into(),
        message: message.into(),
        step_key: "build".into(),
        ..Default::default()
    };
    let first = scope.events(0, 1).await?;
    assert!(first.more);
    let cursor = scope.events(first.next, 100).await?.next;
    let malformed = [line("discard"), line("invalid\0text")];
    assert!(matches!(
        scope.append_logs(run.id, &malformed).await,
        Err(Error::Invalid(_))
    ));
    let mut wrong = line("wrong attempt");
    wrong.attempt_id = Some(Uuid::now_v7());
    assert!(matches!(
        scope.append_logs(run.id, &[line("discard"), wrong]).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(scope.events(cursor, 100).await?.next, cursor);
    let mut system = line("Started");
    system.job_id = None;
    system.attempt_id = None;
    system.step_key.clear();
    scope
        .append_logs(
            run.id,
            &[system, line("first"), line("second"), line("last")],
        )
        .await?;
    let page1 = scope.logs(run.id, None, None, 0, 2).await?;
    assert!(page1.more);
    assert_eq!(page1.entries[0].message, "Started");
    assert_eq!(page1.entries[0].step_key, "");
    assert_eq!(page1.entries[1].message, "first");
    assert_eq!(page1.next, page1.entries[1].sequence);
    assert!(page1.next < i64::MAX);
    let page2 = scope
        .logs(run.id, Some(job), Some(attempt), page1.next, 2)
        .await?;
    assert!(!page2.more);
    assert_eq!(page2.entries[0].message, "second");
    assert_eq!(page2.entries[1].message, "last");
    assert_eq!(
        scope
            .logs(run.id, None, Some(attempt), 0, 10)
            .await?
            .entries
            .len(),
        3
    );
    assert_eq!(
        scope
            .logs(run.id, Some(Uuid::now_v7()), None, 0, 10)
            .await?
            .entries
            .len(),
        0
    );
    assert_eq!(
        scope.logs(run.id, None, None, page2.next, 10).await?.next,
        page2.next
    );
    let events = scope.events(cursor, 10).await?;
    assert_eq!(events.entries.len(), 1);
    assert_eq!(events.entries[0].data["sequence"], page2.next);
    assert_eq!(events.entries[0].data["count"], 4);
    let other = common::target(&store, &actor).await?;
    let outsider = store.scope(actor.id, other.id);
    assert!(matches!(
        outsider.logs(run.id, None, None, 0, 100).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        outsider.append_logs(run.id, &[line("cross Target")]).await,
        Err(Error::Invalid(_))
    ));
    Ok(())
}
