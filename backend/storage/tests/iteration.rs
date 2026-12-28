mod common;

use airstrike_model::{
    Access, Message, MessageRole, MessageStatus, Run, SaveDefinition, State, Target, digest,
};
use airstrike_storage::{Command, Error, Iteration, Scope, Store};
use chrono::Utc;
use uuid::Uuid;

async fn request(scope: &Scope) -> anyhow::Result<Uuid> {
    let now = Utc::now();
    let message = Message {
        id: Uuid::now_v7(),
        actor: scope.actor_id(),
        target_id: scope.target_id(),
        agent: "coordinator".into(),
        content: "/iterate exercise the primary workflow".into(),
        role: MessageRole::User,
        status: MessageStatus::Running,
        created_at: now,
        updated_at: now,
        ..Default::default()
    };
    Ok(scope.add_message(None, &message).await?.id)
}

fn finished(run: &mut Run) {
    let now = Utc::now();
    run.status = State::Finished;
    run.finished_at = Some(now);
    let job = &mut run.jobs[0];
    job.status = State::Finished;
    job.finished_at = Some(now);
    let attempt = &mut job.trials[0].attempts[0];
    attempt.status = State::Finished;
    attempt.finished_at = Some(now);
}

async fn advance(scope: &Scope, revision: i32) -> anyhow::Result<Target> {
    let change = SaveDefinition {
        revision,
        reason: "One additional check".into(),
        ..Default::default()
    };
    let cmd = Command::new("definition", Uuid::now_v7(), &change)?;
    Ok(scope.save_definition(&cmd, &change).await?.target)
}

async fn grant(scope: &Scope, actor: Uuid, access: Access) -> anyhow::Result<()> {
    let cmd = Command::new("membership", Uuid::now_v7(), &(actor, access))?;
    scope.change_membership(&cmd, actor, Some(access)).await?;
    Ok(())
}

#[tokio::test]
async fn restart_recovers_only_the_wait_and_competing_claims_launch_one_child() -> anyhow::Result<()>
{
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let id = request(&scope).await?;
    let run = common::draft(&store, &actor, &target).await?;
    let first = Command::new("iteration/first", id, &run.plan.digest)?;
    let launch = || scope.create_iteration_run(&first, target.revision, &run, id, "grants");
    assert_eq!(launch().await?, run);
    assert_eq!(launch().await?, run);
    assert!(scope.claim_iteration(id).await?.is_none());
    let reopened = Store::connect(&std::env::var("AIRSTRIKE_TEST_DATABASE_URL")?).await?;
    let recovery = reopened.scope(actor.id, target.id);
    let checkpoint = Iteration {
        message_id: id,
        run_id: run.id,
        target_revision: target.revision,
        grant_digest: "grants".into(),
    };
    assert_eq!(
        recovery.waiting_iteration(id).await?,
        Some(checkpoint.clone())
    );
    recovery
        .update_run(run.id, None, |run| {
            finished(run);
            Ok(None)
        })
        .await?;
    let (left, right) = tokio::join!(scope.claim_iteration(id), recovery.claim_iteration(id));
    assert_eq!(
        [left?, right?].into_iter().flatten().collect::<Vec<_>>(),
        [checkpoint]
    );
    assert!(recovery.waiting_iteration(id).await?.is_none());
    assert!(scope.claim_iteration(id).await?.is_none());
    let next = advance(&scope, target.revision).await?;
    let mut child = common::draft(&store, &actor, &next).await?;
    child.parent_run_id = Some(run.id);
    let second = Command::new("iteration/child", id, &child.plan.digest)?;
    assert!(matches!(
        scope
            .create_iteration_run(&second, next.revision, &child, id, "other")
            .await,
        Err(Error::Conflict(_))
    ));
    let mut changed = child.clone();
    changed.plan.scope.seed = 5;
    changed.plan.digest.clear();
    changed.plan.digest = digest(&changed.plan);
    assert!(matches!(
        scope
            .create_iteration_run(&second, next.revision, &changed, id, "grants")
            .await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(scope.runs().await?.len(), 1);
    assert!(scope.lookup::<Run>(&second).await?.is_none());
    let submit = || scope.create_iteration_run(&second, next.revision, &child, id, "grants");
    assert_eq!(submit().await?, child);
    let mut extra = common::draft(&store, &actor, &next).await?;
    extra.parent_run_id = Some(run.id);
    let duplicate = Command::new("iteration/child", Uuid::now_v7(), &extra.plan.digest)?;
    assert!(matches!(
        scope
            .create_iteration_run(&duplicate, next.revision, &extra, id, "grants")
            .await,
        Err(Error::Conflict(_))
    ));
    scope
        .update_message(id, |m| {
            m.status = MessageStatus::Completed;
            Ok(())
        })
        .await?;
    assert_eq!(submit().await?, child);
    assert_eq!(launch().await?, run);
    assert_eq!(scope.runs().await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn checkpoint_requires_the_original_requester_role_and_an_active_message()
-> anyhow::Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let admin = store.scope(owner.id, target.id);
    let actor = common::actor(&store).await?;
    let other = common::actor(&store).await?;
    let scope = store.scope(actor.id, target.id);
    let peer = store.scope(other.id, target.id);
    grant(&admin, actor.id, Access::Operator).await?;
    grant(&admin, other.id, Access::Operator).await?;
    let id = request(&scope).await?;
    let mut run = common::draft(&store, &actor, &target).await?;
    finished(&mut run);
    let first = Command::new("iteration/first", id, &run.plan.digest)?;
    assert!(matches!(
        admin
            .create_iteration_run(&first, target.revision, &run, id, "grants")
            .await,
        Err(Error::Conflict(_))
    ));
    assert!(admin.runs().await?.is_empty());
    scope
        .create_iteration_run(&first, target.revision, &run, id, "grants")
        .await?;
    assert!(peer.waiting_iteration(id).await?.is_none());
    assert!(matches!(
        peer.interrupt_iteration(id).await,
        Err(Error::Forbidden)
    ));
    assert!(admin.waiting_iteration(id).await?.is_some());
    assert!(admin.claim_iteration(id).await?.is_none());
    grant(&admin, actor.id, Access::Owner).await?;
    assert!(scope.claim_iteration(id).await?.is_none());
    grant(&admin, actor.id, Access::Operator).await?;
    admin.interrupt_iteration(id).await?;
    admin.interrupt_iteration(id).await?;
    assert!(scope.waiting_iteration(id).await?.is_none());
    assert!(scope.claim_iteration(id).await?.is_none());
    assert_eq!(scope.run_status(run.id).await?, State::Finished);
    Ok(())
}

#[tokio::test]
async fn revision_changes_and_terminal_messages_block_review_after_restart() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let id = request(&scope).await?;
    let mut run = common::draft(&store, &actor, &target).await?;
    finished(&mut run);
    let first = Command::new("iteration/first", id, &run.plan.digest)?;
    scope
        .create_iteration_run(&first, target.revision, &run, id, "grants")
        .await?;
    advance(&scope, target.revision).await?;
    assert!(scope.claim_iteration(id).await?.is_none());
    assert!(scope.waiting_iteration(id).await?.is_some());
    scope
        .update_message(id, |m| {
            m.status = MessageStatus::Interrupted;
            Ok(())
        })
        .await?;
    assert!(scope.waiting_iteration(id).await?.is_none());
    assert!(scope.claim_iteration(id).await?.is_none());
    Ok(())
}

#[tokio::test]
async fn a_claimed_review_cannot_launch_after_role_change_or_interruption() -> anyhow::Result<()> {
    let Some((store, owner, target)) = common::fixture().await? else {
        return Ok(());
    };
    let admin = store.scope(owner.id, target.id);
    let actor = common::actor(&store).await?;
    grant(&admin, actor.id, Access::Operator).await?;
    let scope = store.scope(actor.id, target.id);
    let id = request(&scope).await?;
    let mut run = common::draft(&store, &actor, &target).await?;
    finished(&mut run);
    let first = Command::new("iteration/first", id, &run.plan.digest)?;
    scope
        .create_iteration_run(&first, target.revision, &run, id, "grants")
        .await?;
    assert!(scope.claim_iteration(id).await?.is_some());
    let next = advance(&scope, target.revision).await?;
    let mut child = common::draft(&store, &actor, &next).await?;
    child.parent_run_id = Some(run.id);
    let second = Command::new("iteration/child", id, &child.plan.digest)?;
    let submit = || scope.create_iteration_run(&second, next.revision, &child, id, "grants");
    grant(&admin, actor.id, Access::Owner).await?;
    assert!(matches!(submit().await, Err(Error::Conflict(_))));
    grant(&admin, actor.id, Access::Operator).await?;
    scope.interrupt_iteration(id).await?;
    assert!(matches!(submit().await, Err(Error::Conflict(_))));
    assert!(scope.lookup::<Run>(&second).await?.is_none());
    assert_eq!(scope.runs().await?.len(), 1);
    assert_eq!(scope.run(run.id).await?, run);
    Ok(())
}
