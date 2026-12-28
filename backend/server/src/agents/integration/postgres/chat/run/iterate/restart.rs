use super::*;
use crate::auth::{Auth, Principal};

#[derive(PartialEq)]
enum Startup {
    Same,
    MissingPrincipal,
    ChangedWorker,
    Revoked,
}

async fn transfer_ownership(chat: &mut Chat) -> anyhow::Result<Principal> {
    let original = chat.scope.actor_id();
    let next = Principal::issue("New owner".into(), false).0;
    chat.store
        .ensure_actor(&airstrike_storage::Actor {
            id: next.id,
            name: next.name.clone(),
        })
        .await?;
    let promote = Command::new("grant", Uuid::now_v7(), &(next.id, Access::Owner))?;
    chat.scope
        .change_membership(&promote, next.id, Some(Access::Owner))
        .await?;
    chat.scope = chat.store.scope(next.id, chat.scope.target_id());
    let revoke = Command::new("revoke", Uuid::now_v7(), &original)?;
    chat.scope
        .change_membership(&revoke, original, None)
        .await?;
    Ok(next)
}

async fn restart(chat: &mut Chat, startup: Startup) -> anyhow::Result<()> {
    let id = chat.scope.active_messages().await?[0].id;
    let before = chat
        .scope
        .waiting_iteration(id)
        .await?
        .expect("waiting on first run");
    if !chat.service.active.stopping() {
        chat.service.shutdown().await;
    }
    let waiting = chat
        .scope
        .waiting_iteration(id)
        .await?
        .expect("wait survives shutdown");
    assert_eq!(waiting, before);
    assert_eq!(waiting.run_id, chat.scope.runs().await?[0].id);
    let mut principal = Principal::issue("Chat tester".into(), false).0;
    if startup != Startup::MissingPrincipal {
        principal.id = chat.scope.actor_id();
    }
    let mut principals = vec![principal];
    if startup == Startup::Revoked {
        // Both actors remain configured on the server. Only Target membership changed.
        principals.push(transfer_ownership(chat).await?);
    }
    let auth = Auth::new(&principals)?;
    let grants = if startup == Startup::ChangedWorker {
        Arc::new(BTreeMap::from([("local".into(), Uuid::now_v7())]))
    } else {
        chat.service.grants.clone()
    };
    chat.service = chat
        .simulator
        .service(chat.scope.target_id())
        .with_bindings(chat.service.bindings.clone(), grants);
    chat.service
        .resume_iterations(&chat.scope, &chat.store, &auth, &chat.dispatcher)
        .await?;
    chat.service.recover(&chat.scope).await?;
    Ok(())
}

#[tokio::test]
async fn same_authority_resumes_only_the_pending_review() -> anyhow::Result<()> {
    let Some(cycle) = exercise(improve, async |chat| restart(chat, Startup::Same).await).await?
    else {
        return Ok(());
    };
    let Cycle {
        chat,
        settled,
        runs,
    } = cycle;
    assert_eq!(
        settled.status,
        MessageStatus::Completed,
        "{}",
        settled.error
    );
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].parent_run_id, Some(runs[0].id));
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 2);
    assert_eq!(chat.simulator.calls("thread/start")?.len(), 1);
    assert_eq!(chat.simulator.calls("thread/resume")?.len(), 1);
    assert_eq!(chat.scope.messages(None).await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn startup_cannot_review_for_a_revoked_author_under_a_new_owner() -> anyhow::Result<()> {
    let Some(cycle) = with_review_control(
        improve,
        async |chat| {
            chat.service.shutdown().await;
            Ok(())
        },
        async |chat, id| {
            chat.finished(id).await?;
            restart(chat, Startup::Revoked).await
        },
    )
    .await?
    else {
        return Ok(());
    };
    assert_eq!(cycle.settled.status, MessageStatus::Uncertain);
    assert_ne!(cycle.chat.scope.actor_id(), cycle.settled.actor);
    assert_eq!(cycle.runs.len(), 1);
    assert_eq!(cycle.chat.simulator.calls("turn/start")?.len(), 1);
    assert!(cycle.chat.simulator.calls("thread/resume")?.is_empty());
    assert_eq!(cycle.chat.scope.detail().await?.target.revision, 3);
    Ok(())
}

#[tokio::test]
async fn recovery_never_borrows_another_principal_or_host_grant() -> anyhow::Result<()> {
    for startup in [Startup::MissingPrincipal, Startup::ChangedWorker] {
        let Some(cycle) = exercise(improve, async |chat| restart(chat, startup).await).await?
        else {
            return Ok(());
        };
        let Cycle {
            chat,
            settled,
            runs,
        } = cycle;
        assert_ne!(settled.status, MessageStatus::Completed);
        assert_eq!(runs.len(), 1);
        assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
        assert!(chat.simulator.calls("thread/resume")?.is_empty());
        assert_eq!(chat.scope.detail().await?.target.revision, 3);
    }
    Ok(())
}
