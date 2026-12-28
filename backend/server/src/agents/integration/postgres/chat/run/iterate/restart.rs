use super::*;
use crate::auth::{Auth, Principal};

#[derive(PartialEq)]
enum Startup {
    Same,
    MissingPrincipal,
    ChangedWorker,
}

async fn restart(chat: &mut Chat, startup: Startup) -> anyhow::Result<()> {
    let id = chat.scope.active_messages().await?[0].id;
    let before = chat
        .scope
        .waiting_iteration(id)
        .await?
        .expect("waiting on first run");
    chat.service.shutdown().await;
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
    let auth = Auth::new(&[principal])?;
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
