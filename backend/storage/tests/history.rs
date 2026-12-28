mod common;

use airstrike_model::{
    Access, Incident, IncidentCommand, IncidentEntry, IncidentStatus, Message, MessageRole,
    MessageStatus, SaveDefinition,
};
use airstrike_storage::{Command, Error};
use chrono::Utc;
use serde_json::json;
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
async fn newer_decision_fields_never_rewrite_old_incident_entries() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    // Seed the earlier receipt shape under the restricted runtime role. The
    // database compares every original action exactly on subsequent updates.
    let id = Uuid::now_v7();
    let legacy = json!({
        "id": id, "target_id": target.id, "run_id": run.id, "job_id": null,
        "revision": 1, "status": "open", "actions": [{
            "actor": actor.name, "command": "note", "note": "Earlier entry",
            "created_at": Utc::now()
        }]
    });
    let mut db = PgConnection::connect(&std::env::var("AIRSTRIKE_TEST_DATABASE_URL")?).await?;
    let mut tx = db.begin().await?;
    sqlx::query(
        "SELECT set_config('airstrike.actor_id', $1, true),
                set_config('airstrike.target_id', $2, true)",
    )
    .bind(actor.id.to_string())
    .bind(target.id.to_string())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO recovery.incident (id, target_id, run_id, revision, status, data)
         VALUES ($1, $2, $3, 1, 'open', $4)",
    )
    .bind(id)
    .bind(target.id)
    .bind(run.id)
    .bind(legacy)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let entry = IncidentEntry {
        actor: actor.name,
        note: "Additional evidence".into(),
        target_revision: target.revision,
        request_id: Some(Uuid::now_v7()),
        created_at: Utc::now(),
        ..Default::default()
    };
    let cmd = Command::new("note", Uuid::now_v7(), &entry)?;
    scope
        .update_incident(id, &cmd, |issue| {
            issue.actions.push(entry.clone());
            Ok(())
        })
        .await?;
    let updated = scope.incident(id).await?;
    assert_eq!(updated.actions.len(), 2);
    assert_eq!(updated.actions[0].note, "Earlier entry");
    assert_eq!(updated.actions[1], entry);
    Ok(())
}

#[tokio::test]
async fn stale_target_revision_blocks_new_approvals_but_preserves_replays() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let issue = Incident {
        id: Uuid::now_v7(),
        target_id: target.id,
        run_id: run.id,
        revision: 1,
        status: IncidentStatus::AwaitingApproval,
        ..Default::default()
    };
    scope.create_incident(&issue).await?;
    let approval = Command::new("approve", Uuid::now_v7(), &issue.id)?;
    let accepted = scope
        .update_incident_at(issue.id, &approval, target.revision, |i| {
            i.status = IncidentStatus::Approved;
            Ok(())
        })
        .await?;
    let change = SaveDefinition {
        revision: target.revision,
        reason: "Revised plan".into(),
        ..Default::default()
    };
    let save = Command::new("definition", Uuid::now_v7(), &change)?;
    scope.save_definition(&save, &change).await?;
    let unexpected = |_: &mut Incident| panic!("stale or replayed callback ran");
    let fresh = Command::new("approve", Uuid::now_v7(), &issue.id)?;
    assert!(matches!(
        scope
            .update_incident_at(issue.id, &fresh, target.revision, unexpected)
            .await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        scope
            .update_incident_at(issue.id, &approval, target.revision, unexpected)
            .await?,
        accepted
    );
    Ok(())
}

#[tokio::test]
async fn incident_retries_append_once_and_require_owner_resolution() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let run = common::run(&store, &actor, &target).await?;
    let now = Utc::now();
    let issue = Incident {
        id: Uuid::now_v7(),
        revision: 1,
        target_id: target.id,
        run_id: run.id,
        job_id: Some(run.jobs[0].id),
        title: "Unverified process".into(),
        detail: "private-detail".into(),
        created_at: now,
        updated_at: now,
        ..Default::default()
    };
    scope.create_incident(&issue).await?;
    let operator = common::actor(&store).await?;
    let grant = Command::new("grant", Uuid::now_v7(), &(operator.id, Access::Operator))?;
    scope
        .change_membership(&grant, operator.id, Some(Access::Operator))
        .await?;
    let investigation = store.scope(operator.id, target.id);
    let entry = IncidentEntry {
        actor: operator.name,
        command: IncidentCommand::Investigate,
        note: "private-note".into(),
        created_at: now,
        ..Default::default()
    };
    let command = Command::new("investigate", Uuid::now_v7(), &entry)?;
    let append = |incident: &mut Incident| {
        incident.actions.push(entry.clone());
        incident.status = IncidentStatus::Investigating;
        Ok(())
    };
    let (a, b) = tokio::join!(
        investigation.update_incident(issue.id, &command, append),
        investigation.update_incident(issue.id, &command, append)
    );
    let saved = a?;
    assert_eq!(saved, b?);
    assert_eq!(saved.revision, 2);
    assert_eq!(saved.actions, [entry]);
    let resolve = Command::new("resolve", Uuid::now_v7(), &saved.revision)?;
    let verify = |incident: &mut Incident| {
        incident.status = IncidentStatus::Resolved;
        incident.resolution = "Verified".into();
        Ok(())
    };
    assert!(matches!(
        investigation
            .update_incident(issue.id, &resolve, verify)
            .await,
        Err(Error::Forbidden)
    ));
    assert_eq!(scope.incident(issue.id).await?, saved);
    let closed = scope.update_incident(issue.id, &resolve, verify).await?;
    assert_eq!(closed.revision, 3);
    assert_eq!(closed.status, IncidentStatus::Resolved);
    assert_eq!(scope.incidents().await?, [closed]);

    let other = common::target(&store, &actor).await?;
    let second = store.scope(actor.id, other.id);
    assert!(second.incidents().await?.is_empty());
    assert!(matches!(
        second.incident(issue.id).await,
        Err(Error::NotFound)
    ));
    let cross_reference = Incident {
        id: Uuid::now_v7(),
        target_id: other.id,
        ..issue
    };
    assert!(matches!(
        second.create_incident(&cross_reference).await,
        Err(Error::Invalid(_))
    ));
    let events = scope.events(0, 100).await?;
    let updates: Vec<_> = events
        .entries
        .iter()
        .filter(|e| e.kind == "incident.updated")
        .collect();
    assert_eq!(updates.len(), 2);
    assert!(updates.iter().all(|e| e.run_id == Some(run.id)));
    assert!(!serde_json::to_string(&events)?.contains("private-"));
    Ok(())
}

#[tokio::test]
async fn provider_receipts_are_scoped_private_and_bound_once() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let other = common::target(&store, &actor).await?;
    let second = store.scope(actor.id, other.id);
    let receipt = |target_id: Uuid, id: &str| {
        json!({
            "target_id": target_id, "provider": "codex",
            "connection": format!("private-connection-{target_id}"), "id": id,
        })
    };
    let a = receipt(target.id, "private-thread-a");
    let b = receipt(target.id, "private-thread-b");
    let (one, two) = tokio::join!(
        scope.set_thread("coordinator", "account", &a),
        scope.set_thread("coordinator", "account", &b)
    );
    let winner = match (one, two) {
        (Ok(()), Err(Error::Conflict(_))) => a,
        (Err(Error::Conflict(_)), Ok(())) => b,
        result => panic!("expected exactly one successful binding, got {result:?}"),
    };
    scope.set_thread("coordinator", "account", &winner).await?;
    assert_eq!(
        scope.thread("coordinator", "account").await?.as_ref(),
        Some(&winner)
    );
    assert!(scope.thread("coordinator", "fresh").await?.is_none());
    assert!(scope.thread("analyst", "account").await?.is_none());
    assert!(matches!(
        scope.set_thread("analyst", "account", &winner).await,
        Err(Error::Conflict(_))
    ));

    assert!(matches!(
        second.set_thread("coordinator", "account", &winner).await,
        Err(Error::Invalid(_))
    ));
    assert!(second.thread("coordinator", "account").await?.is_none());
    let same_native_id = receipt(other.id, winner["id"].as_str().unwrap());
    second
        .set_thread("coordinator", "account", &same_native_id)
        .await?;
    assert_eq!(
        second.thread("coordinator", "account").await?,
        Some(same_native_id)
    );
    let visitor = common::actor(&store).await?;
    let unauthorized = store.scope(visitor.id, target.id);
    assert!(matches!(
        unauthorized.thread("coordinator", "account").await,
        Err(Error::NotFound | Error::Forbidden)
    ));
    let grant = Command::new("grant", Uuid::now_v7(), &(visitor.id, Access::Viewer))?;
    scope
        .change_membership(&grant, visitor.id, Some(Access::Viewer))
        .await?;
    assert!(matches!(
        unauthorized.thread("coordinator", "account").await,
        Err(Error::Forbidden)
    ));

    let events = scope.events(0, 100).await?;
    assert_eq!(
        events
            .entries
            .iter()
            .filter(|e| e.kind == "thread.bound")
            .count(),
        1
    );
    assert!(!serde_json::to_string(&events)?.contains("private-"));
    Ok(())
}

fn prompt(actor: Uuid, target_id: Uuid, agent: &str) -> Message {
    let now = Utc::now();
    Message {
        id: Uuid::now_v7(),
        actor,
        target_id,
        agent: agent.into(),
        content: "private-question".into(),
        role: MessageRole::User,
        status: MessageStatus::Queued,
        created_at: now,
        updated_at: now,
        ..Default::default()
    }
}

#[tokio::test]
async fn concurrent_turns_replay_once_and_preserve_message_history() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let first = prompt(actor.id, target.id, "coordinator");
    let retry = prompt(actor.id, target.id, "coordinator");
    let key = Uuid::now_v7();
    let cmd = Command::new("messages", key, &first.content)?;
    let (a, b) = tokio::join!(
        scope.add_message(Some(&cmd), &first),
        scope.add_message(Some(&cmd), &retry)
    );
    let accepted = a?;
    assert_eq!(accepted, b?);
    let changed = Command::new("messages", key, "different request")?;
    assert!(matches!(
        scope.add_message(Some(&changed), &retry).await,
        Err(Error::Conflict(_))
    ));
    let independent = prompt(actor.id, target.id, "analyst");
    scope.add_message(None, &independent).await?;
    let running = scope
        .update_message(accepted.id, |m| {
            m.status = MessageStatus::Running;
            Ok(())
        })
        .await?;
    let overlapping = prompt(actor.id, target.id, "coordinator");
    assert!(matches!(
        scope.add_message(None, &overlapping).await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        scope
            .update_message(accepted.id, |m| {
                m.content.clear();
                Ok(())
            })
            .await,
        Err(Error::Invalid(_))
    ));
    let reply = Message {
        reply_to: Some(accepted.id),
        role: MessageRole::Assistant,
        content: "private-answer".into(),
        status: MessageStatus::Completed,
        ..prompt(actor.id, target.id, "coordinator")
    };
    let finish = |m: &mut Message| {
        m.status = MessageStatus::Completed;
        Ok(())
    };
    let duplicate = Message {
        id: independent.id,
        ..reply.clone()
    };
    assert!(matches!(
        scope.finish_turn(accepted.id, &duplicate, finish).await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        scope.active_messages().await?,
        [running, independent.clone()]
    );
    let complete = scope.finish_turn(accepted.id, &reply, finish).await?;
    assert!(matches!(
        scope.finish_turn(accepted.id, &reply, finish).await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        scope.active_messages().await?,
        std::slice::from_ref(&independent)
    );
    assert_eq!(
        scope.messages(Some("coordinator")).await?,
        [complete.clone(), reply.clone()]
    );
    assert_eq!(scope.messages(None).await?, [complete, independent, reply]);
    let events = scope.events(0, 100).await?;
    assert_eq!(
        events
            .entries
            .iter()
            .filter(|e| e.kind == "message.added")
            .count(),
        3
    );
    assert!(!serde_json::to_string(&events)?.contains("private-"));
    Ok(())
}

#[tokio::test]
async fn racing_interruption_and_completion_leave_one_consistent_outcome() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let running = Message {
        status: MessageStatus::Running,
        ..prompt(actor.id, target.id, "coordinator")
    };
    scope.add_message(None, &running).await?;
    let reply = Message {
        reply_to: Some(running.id),
        role: MessageRole::Assistant,
        status: MessageStatus::Completed,
        content: "answer".into(),
        ..prompt(actor.id, target.id, "coordinator")
    };
    let (finish, interrupt) = tokio::join!(
        scope.finish_turn(running.id, &reply, |m| {
            m.status = MessageStatus::Completed;
            Ok(())
        }),
        scope.update_message(running.id, |m| {
            m.status = MessageStatus::Interrupted;
            Ok(())
        })
    );
    let history = scope.messages(None).await?;
    match (finish, interrupt) {
        (Ok(completed), Err(Error::Conflict(_))) => assert_eq!(history, [completed, reply]),
        (Err(Error::Conflict(_)), Ok(interrupted)) => assert_eq!(history, [interrupted]),
        outcome => panic!("expected a single terminal turn, got {outcome:?}"),
    }
    assert!(scope.active_messages().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn replies_must_reference_the_same_agent_and_target() -> anyhow::Result<()> {
    let Some((store, actor, target)) = common::fixture().await? else {
        return Ok(());
    };
    let scope = store.scope(actor.id, target.id);
    let other = common::target(&store, &actor).await?;
    let second = store.scope(actor.id, other.id);
    let request = prompt(actor.id, target.id, "coordinator");
    scope.add_message(None, &request).await?;
    assert!(second.messages(None).await?.is_empty());
    assert!(matches!(
        second.update_message(request.id, |_| Ok(())).await,
        Err(Error::NotFound)
    ));
    let mut reply = Message {
        reply_to: Some(request.id),
        role: MessageRole::Assistant,
        status: MessageStatus::Completed,
        ..prompt(actor.id, other.id, "coordinator")
    };
    assert!(matches!(
        second.add_message(None, &reply).await,
        Err(Error::Invalid(_))
    ));
    reply.target_id = target.id;
    reply.agent = "analyst".into();
    assert!(matches!(
        scope.add_message(None, &reply).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(scope.messages(None).await?, [request]);
    Ok(())
}
