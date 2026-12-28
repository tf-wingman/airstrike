//! Opt in with both test URLs pointing to a disposable AirStrike cluster.

use super::{Simulator, defaults};
use airstrike_model::{Access, CreateTarget, Definition, Message, MessageStatus};
use airstrike_storage::{Actor, Command, Error, Scope, Store};
use chrono::Utc;
use uuid::Uuid;

pub(in crate::agents) async fn project() -> anyhow::Result<Option<(Scope, Store)>> {
    let Ok(url) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
        return Ok(None);
    };
    Store::migrate(&std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?).await?;
    let store = Store::connect(&url).await?;
    let actor = Actor {
        id: Uuid::now_v7(),
        name: "Chat tester".into(),
    };
    store.ensure_actor(&actor).await?;
    let request = CreateTarget {
        name: format!("Chat {}", Uuid::now_v7()),
        source: "fixture".into(),
        source_revision: "v1".into(),
        ..Default::default()
    };
    let cmd = Command::new("create", Uuid::now_v7(), &request)?;
    let definition = Definition {
        agents: defaults(),
        ..Default::default()
    };
    let target = store
        .create_target(actor.id, &cmd, &request, &definition)
        .await?;
    Ok(Some((store.scope(actor.id, target.id), store)))
}

#[tokio::test]
async fn restart_marks_orphaned_turns_without_resubmission() -> anyhow::Result<()> {
    let Some((scope, _)) = project().await? else {
        return Ok(());
    };
    let simulator = Simulator::new()?;
    let service = simulator.service(scope.target_id());
    let now = Utc::now();
    let mut ids = vec![];
    for (agent, status) in [
        ("coordinator", MessageStatus::Queued),
        ("analyst", MessageStatus::Running),
    ] {
        let message = Message {
            id: Uuid::now_v7(),
            target_id: scope.target_id(),
            actor: scope.actor_id(),
            agent: agent.into(),
            content: "Explain recent tests.".into(),
            status,
            created_at: now,
            updated_at: now,
            ..Default::default()
        };
        ids.push(scope.add_message(None, &message).await?.id);
    }
    service.recover(&scope).await?;
    let messages = scope.messages(None).await?;
    assert!(scope.active_messages().await?.is_empty());
    assert_eq!(messages.iter().map(|m| m.id).collect::<Vec<_>>(), ids);
    assert_eq!(messages[0].status, MessageStatus::Interrupted);
    assert_eq!(messages[1].status, MessageStatus::Uncertain);
    assert!(messages.iter().all(|m| !m.error.is_empty()));
    service.recover(&scope).await?;
    assert_eq!(scope.messages(None).await?, messages);
    assert!(!simulator.0.path().join("calls").exists());
    Ok(())
}

async fn operator(store: &Store, owner: &Scope) -> anyhow::Result<Scope> {
    let actor = Actor {
        id: Uuid::now_v7(),
        name: "Chat operator".into(),
    };
    store.ensure_actor(&actor).await?;
    let grant = Command::new("grant", Uuid::now_v7(), &(actor.id, Access::Operator))?;
    owner
        .change_membership(&grant, actor.id, Some(Access::Operator))
        .await?;
    Ok(store.scope(actor.id, owner.target_id()))
}

#[tokio::test]
async fn interrupt_rechecks_membership_and_turn_ownership() -> anyhow::Result<()> {
    let Some((owner, store)) = project().await? else {
        return Ok(());
    };
    let author = operator(&store, &owner).await?;
    let other = operator(&store, &owner).await?;
    let simulator = Simulator::new()?;
    let agents = simulator.service(owner.target_id());
    let turn = Message {
        id: Uuid::now_v7(),
        target_id: owner.target_id(),
        actor: author.actor_id(),
        agent: "coordinator".into(),
        status: MessageStatus::Running,
        content: "Check this project.".into(),
        ..Default::default()
    };
    let ticket = agents.active.enter(turn.id)?;
    author.add_message(None, &turn).await?;
    agents.recover(&owner).await?;
    assert_eq!(owner.active_messages().await?, std::slice::from_ref(&turn));
    assert!(matches!(
        agents.interrupt(&other, &turn.agent).await,
        Err(Error::Forbidden)
    ));
    let demote = Command::new("demote", Uuid::now_v7(), &(turn.actor, Access::Viewer))?;
    owner
        .change_membership(&demote, turn.actor, Some(Access::Viewer))
        .await?;
    assert!(matches!(
        agents.interrupt(&author, &turn.agent).await,
        Err(Error::Forbidden)
    ));
    assert!(!ticket.cancel.is_cancelled());
    agents.interrupt(&owner, &turn.agent).await?;
    assert!(ticket.cancel.is_cancelled());
    // Only the provider can confirm interruption.
    assert_eq!(owner.active_messages().await?, [turn]);
    drop(ticket);
    agents.recover(&owner).await?;
    assert!(owner.active_messages().await?.is_empty());
    Ok(())
}
