mod common;

use airstrike_model::{
    Access, CheckResult, JudgeReference, ReferenceInput, Run, State, Target, UpdateTarget, Verdict,
    digest,
};
use airstrike_storage::{Actor, Command, Error, Store};
use chrono::Utc;
use uuid::Uuid;

async fn fixture() -> anyhow::Result<Option<(Store, Actor, Target, Run)>> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(None);
    };
    let mut run = common::draft(&store, &actor, &target).await?;
    let now = Utc::now();
    run.status = State::Finished;
    run.finished_at = Some(now);
    let job = &mut run.jobs[0];
    job.status = State::Finished;
    job.finished_at = Some(now);
    let trial = &mut job.trials[0];
    let attempt = &mut trial.attempts[0];
    attempt.status = State::Finished;
    attempt.finished_at = Some(now);
    let check = |key: &str, provisional| CheckResult {
        key: key.into(),
        assignment_key: job.assignment_key.clone(),
        trial_id: trial.id,
        attempt_id: Some(attempt.id),
        provisional,
        verdict: Verdict::Pass,
        ..Default::default()
    };
    run.assessment.checks = vec![
        check("quality", true),
        check("accuracy", true),
        check("status", false),
    ];
    run.assessment.digest = digest(&run.assessment);
    let cmd = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    let scope = store.scope(actor.id, target.id);
    let run = scope.create_run(&cmd, target.revision, &run).await?;
    Ok(Some((store, actor, target, run)))
}

fn input(run: &Run, key: &str) -> ReferenceInput {
    let trial = &run.jobs[0].trials[0];
    ReferenceInput {
        assessment_digest: run.assessment.digest.clone(),
        key: key.into(),
        trial_id: trial.id,
        attempt_id: trial.attempts[0].id,
        verdict: Verdict::Fail,
        reason: "Private review notes".into(),
        previous_id: None,
    }
}

fn submit(input: &ReferenceInput) -> airstrike_storage::Result<Command> {
    Command::new("reference", Uuid::now_v7(), input)
}

#[tokio::test]
async fn competing_corrections_leave_one_head_and_the_original_run_intact() -> anyhow::Result<()> {
    let Some((store, actor, target, run)) = fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let cursor = scope.event_cursor().await?;
    assert!(scope.judge_references(run.id).await?.is_empty());
    let original = input(&run, "quality");
    let cmd = submit(&original)?;
    let first = scope
        .record_judge_reference(&cmd, run.id, &original)
        .await?;
    assert_eq!(first.reviewer_id, actor.id);
    assert_eq!(first.target_id, target.id);
    assert_eq!(first.run_id, run.id);
    let other = input(&run, "accuracy");
    let earlier = scope
        .record_judge_reference(&submit(&other)?, run.id, &other)
        .await?;

    let correction = |verdict| ReferenceInput {
        verdict,
        previous_id: Some(first.id),
        ..original.clone()
    };
    let a = correction(Verdict::Pass);
    let b = correction(Verdict::Inconclusive);
    let (left, right) = (submit(&a)?, submit(&b)?);
    let (one, two) = tokio::join!(
        scope.record_judge_reference(&left, run.id, &a),
        scope.record_judge_reference(&right, run.id, &b)
    );
    let (latest, stale) = match (one, two) {
        (Ok(row), Err(Error::Conflict(_))) => (row, right),
        (Err(Error::Conflict(_)), Ok(row)) => (row, left),
        outcome => panic!("expected one accepted correction, got {outcome:?}"),
    };
    assert!(scope.lookup::<JudgeReference>(&stale).await?.is_none());
    assert_eq!(latest.previous_id, Some(first.id));
    assert!(matches!(
        scope.record_judge_reference(&submit(&a)?, run.id, &a).await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        scope
            .record_judge_reference(&submit(&original)?, run.id, &original)
            .await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        scope
            .record_judge_reference(&cmd, run.id, &original)
            .await?,
        first
    );
    assert_eq!(
        scope.judge_references(run.id).await?,
        [earlier, latest.clone()]
    );
    assert_eq!(
        scope
            .judge_history(run.id, &original.key, original.trial_id)
            .await?,
        [latest, first]
    );
    assert_eq!(scope.run(run.id).await?, run);
    let events = scope.events(cursor, 20).await?.entries;
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|e| e.kind == "judge_reference.recorded" && e.run_id == Some(run.id))
    );
    assert!(!serde_json::to_string(&events)?.contains(&original.reason));
    Ok(())
}

#[tokio::test]
async fn operators_record_and_viewers_can_read_after_archive() -> anyhow::Result<()> {
    let Some((store, actor, target, run)) = fixture().await? else {
        return Ok(());
    };
    let admin = store.scope(actor.id, target.id);
    let reviewer = common::actor(&store).await?;
    let scope = store.scope(reviewer.id, target.id);
    let grant = async |role| {
        let cmd = Command::new("membership", Uuid::now_v7(), &(reviewer.id, role))?;
        admin.change_membership(&cmd, reviewer.id, Some(role)).await
    };
    let input = input(&run, "quality");
    let cmd = submit(&input)?;
    let record = || scope.record_judge_reference(&cmd, run.id, &input);
    assert!(matches!(record().await, Err(Error::NotFound)));
    grant(Access::Operator).await?;
    let row = record().await?;
    assert_eq!(row.reviewer_id, reviewer.id);
    grant(Access::Viewer).await?;
    assert!(matches!(record().await, Err(Error::Forbidden)));
    let other = common::target(&store, &actor).await?;
    let foreign = store.scope(actor.id, other.id);
    assert!(matches!(
        foreign.judge_references(run.id).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        foreign
            .judge_history(run.id, &input.key, input.trial_id)
            .await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        foreign.record_judge_reference(&cmd, run.id, &input).await,
        Err(Error::NotFound)
    ));
    let archive = UpdateTarget {
        revision: target.revision,
        archived: true,
        name: target.name,
        source: target.source,
        source_revision: target.source_revision,
        description: target.description,
    };
    let change = Command::new("archive", Uuid::now_v7(), &archive)?;
    admin.update_target(&change, &archive).await?;
    assert_eq!(
        scope.judge_references(run.id).await?,
        std::slice::from_ref(&row)
    );
    assert_eq!(
        scope
            .judge_history(run.id, &input.key, input.trial_id)
            .await?,
        [row]
    );
    // An unreviewed check rules out a conflict caused by a stale predecessor.
    let fresh = ReferenceInput {
        key: "accuracy".into(),
        ..input
    };
    assert!(matches!(
        admin
            .record_judge_reference(&submit(&fresh)?, run.id, &fresh)
            .await,
        Err(Error::Conflict(_))
    ));
    Ok(())
}

#[tokio::test]
async fn invalid_judge_bindings_roll_back_the_command_and_event() -> anyhow::Result<()> {
    let Some((store, actor, target, run)) = fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let cursor = scope.event_cursor().await?;
    for edit in [
        |i: &mut ReferenceInput| i.key = "status".into(),
        |i: &mut ReferenceInput| i.assessment_digest = "other".into(),
        |i: &mut ReferenceInput| i.trial_id = Uuid::now_v7(),
        |i: &mut ReferenceInput| i.attempt_id = Uuid::now_v7(),
        |i: &mut ReferenceInput| i.verdict = Verdict::Running,
        |i: &mut ReferenceInput| i.reason.clear(),
    ] {
        let mut proposal = input(&run, "accuracy");
        edit(&mut proposal);
        let cmd = submit(&proposal)?;
        assert!(matches!(
            scope.record_judge_reference(&cmd, run.id, &proposal).await,
            Err(Error::Invalid(_))
        ));
        assert!(scope.lookup::<JudgeReference>(&cmd).await?.is_none());
    }
    assert_eq!(scope.event_cursor().await?, cursor);
    assert!(scope.judge_references(run.id).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn history_keeps_the_latest_hundred_in_descending_order() -> anyhow::Result<()> {
    let Some((store, actor, target, run)) = fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let mut proposal = input(&run, "accuracy");
    let mut submitted = Vec::new();
    for ordinal in 1..=101 {
        proposal.reason = format!("Evidence review {ordinal}");
        let row = scope
            .record_judge_reference(&submit(&proposal)?, run.id, &proposal)
            .await?;
        proposal.previous_id = Some(row.id);
        submitted.push(row);
    }
    let history = scope
        .judge_history(run.id, &proposal.key, proposal.trial_id)
        .await?;
    assert_eq!(history.len(), 100);
    assert!(history.iter().eq(submitted.iter().rev().take(100)));
    assert_eq!(scope.judge_references(run.id).await?, &history[..1]);
    assert!(
        scope
            .judge_history(run.id, "quality", proposal.trial_id)
            .await?
            .is_empty()
    );
    Ok(())
}
