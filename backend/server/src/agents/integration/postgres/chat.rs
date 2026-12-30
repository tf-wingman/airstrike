mod changes;
mod run;

use super::super::{Agents, Simulator};
use super::project;
use crate::{artifacts::ArtifactStore, dispatcher::Dispatcher};
use airstrike_model::{Access, Message, MessageRole, MessageStatus, SendMessage};
use airstrike_storage::{Command, Error, Scope, Store};
use std::time::Duration;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

struct Chat {
    scope: Scope,
    store: Store,
    service: Agents,
    dispatcher: Dispatcher,
    simulator: Simulator,
}

impl Chat {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some((scope, store)) = project().await? else {
            return Ok(None);
        };
        let simulator = Simulator::new()?;
        let service = simulator.service(scope.target_id());
        let artifacts = ArtifactStore::new(simulator.0.path().join("artifacts"))?;
        let dispatcher = Dispatcher::new(Default::default(), artifacts, service.clone());
        Ok(Some(Self {
            scope,
            store,
            service,
            dispatcher,
            simulator,
        }))
    }

    async fn send(&self, key: Uuid, content: &str) -> airstrike_storage::Result<Message> {
        self.send_as(&self.scope, key, content).await
    }

    async fn send_as(
        &self,
        scope: &Scope,
        key: Uuid,
        content: &str,
    ) -> airstrike_storage::Result<Message> {
        let request = SendMessage {
            agent: "coordinator".into(),
            content: content.into(),
            ..Default::default()
        };
        self.submit(scope, key, request).await
    }

    async fn submit(
        &self,
        scope: &Scope,
        key: Uuid,
        request: SendMessage,
    ) -> airstrike_storage::Result<Message> {
        let cmd = Command::new(format!("messages/{}", scope.target_id()), key, &request)?;
        self.service
            .send(scope.clone(), &cmd, request, self.dispatcher.clone())
            .await
    }

    async fn settled(&self, id: Uuid) -> anyhow::Result<Message> {
        timeout(Duration::from_secs(10), async {
            loop {
                if let Some(turn) = self
                    .scope
                    .messages(None)
                    .await?
                    .into_iter()
                    .find(|m| m.id == id && !m.status.active())
                {
                    return Ok(turn);
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await?
    }
}

#[tokio::test]
async fn repeated_sends_create_one_reply_then_resume_the_saved_thread() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    chat.simulator.answer("Look at the run timeline.")?;
    let key = Uuid::now_v7();
    let question = "/review Where are my latest runs?";
    let (a, b) = tokio::join!(chat.send(key, question), chat.send(key, question));
    let first = a?;
    assert_eq!(first, b?);
    let turn = chat.settled(first.id).await?;
    assert_eq!(turn.status, MessageStatus::Completed, "{}", turn.error);
    assert_eq!(chat.send(key, question).await?, first);
    assert!(matches!(
        chat.send(key, "A different request").await,
        Err(Error::Conflict(_))
    ));
    let messages = chat.scope.messages(None).await?;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].role, MessageRole::Assistant);
    assert_eq!(messages[1].reply_to, Some(first.id));
    assert_eq!(messages[1].content, "Look at the run timeline.");
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);

    chat.simulator.answer("No blockers reported.")?;
    let second = chat.send(Uuid::now_v7(), "Any blockers?").await?;
    let turn = chat.settled(second.id).await?;
    assert_eq!(turn.status, MessageStatus::Completed, "{}", turn.error);
    assert_eq!(chat.simulator.calls("thread/start")?.len(), 1);
    let resumes = chat.simulator.calls("thread/resume")?;
    assert_eq!(resumes.len(), 1);
    let turns = chat.simulator.calls("turn/start")?;
    assert_eq!(turns.len(), 2);
    assert_eq!(resumes[0]["threadId"], turns[0]["threadId"]);
    assert_eq!(turns[0]["threadId"], turns[1]["threadId"]);
    let messages = chat.scope.messages(None).await?;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[3].reply_to, Some(second.id));
    assert_eq!(messages[3].content, "No blockers reported.");
    assert!(chat.scope.runs().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn restarting_with_another_connection_never_transfers_a_thread() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let target = chat.scope.target_id();
    chat.simulator.answer("First answer")?;
    let first = chat.send(Uuid::now_v7(), "Hello").await?;
    assert_eq!(
        chat.settled(first.id).await?.status,
        MessageStatus::Completed
    );
    chat.service.shutdown().await;

    let replacement = Simulator::new()?;
    chat.service = replacement.service(target);
    let next = chat.send(Uuid::now_v7(), "Continue").await?;
    let rejected = chat.settled(next.id).await?;
    assert_eq!(rejected.status, MessageStatus::Failed);
    assert_eq!(
        rejected.error,
        airstrike_providers::Error::Binding.to_string()
    );
    assert!(replacement.calls("thread/start")?.is_empty());
    assert!(replacement.calls("thread/resume")?.is_empty());
    assert!(replacement.calls("turn/start")?.is_empty());
    chat.service.shutdown().await;

    chat.service = chat.simulator.service(target);
    chat.simulator.answer("Original session restored.")?;
    let last = chat.send(Uuid::now_v7(), "Continue").await?;
    assert_eq!(
        chat.settled(last.id).await?.status,
        MessageStatus::Completed
    );
    assert_eq!(chat.simulator.calls("thread/start")?.len(), 1);
    assert_eq!(chat.simulator.calls("thread/resume")?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn only_native_confirmation_finishes_a_cancelled_turn() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };

    chat.simulator.hold()?;
    let first = chat.send(Uuid::now_v7(), "Inspect trial").await?;
    chat.simulator.wait_for_start().await?;
    assert!(matches!(
        chat.send(Uuid::now_v7(), "Competing turn").await,
        Err(Error::Conflict(_))
    ));
    chat.service.interrupt(&chat.scope, "coordinator").await?;
    let stopped = chat.settled(first.id).await?;
    assert_eq!(
        stopped.status,
        MessageStatus::Interrupted,
        "{}",
        stopped.error
    );
    assert_eq!(chat.scope.messages(None).await?.len(), 1);
    let interrupts = chat.simulator.calls("turn/interrupt")?;
    assert_eq!(interrupts.len(), 1);
    assert_eq!(
        interrupts[0]["threadId"],
        chat.simulator.calls("turn/start")?[0]["threadId"]
    );
    assert_eq!(interrupts[0]["turnId"], "fixture-turn");
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn disconnected_accepted_turn_is_uncertain_and_never_replayed() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    std::fs::write(chat.simulator.0.path().join("disconnect"), "")?;
    let key = Uuid::now_v7();
    let prompt = "Interpret the report";
    let first = chat.send(key, prompt).await?;
    let settled = chat.settled(first.id).await?;
    assert_eq!(
        settled.status,
        MessageStatus::Uncertain,
        "{}",
        settled.error
    );
    assert_eq!(chat.send(key, prompt).await?.id, first.id);
    assert_eq!(chat.scope.messages(None).await?.len(), 1);
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_revoked_operator_cannot_apply_an_edit_or_block_the_owner() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let author = super::operator(&chat.store, &chat.scope).await?;
    let fixture = chat.simulator.0.path();
    chat.simulator.hold()?;
    let first = chat
        .send_as(&author, Uuid::now_v7(), "/edit Add the greeting")
        .await?;
    chat.simulator.wait_for_start().await?;
    let demote = Command::new(
        "demote",
        Uuid::now_v7(),
        &(author.actor_id(), Access::Viewer),
    )?;
    chat.scope
        .change_membership(&demote, author.actor_id(), Some(Access::Viewer))
        .await?;
    timeout(Duration::from_secs(10), async {
        while chat.service.active.get(first.id).is_some() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    assert_eq!(chat.simulator.calls("turn/interrupt")?.len(), 1);
    assert_eq!(chat.scope.detail().await?.target.revision, 1);
    std::fs::remove_file(fixture.join("hold"))?;
    chat.simulator.answer("Ready to help.")?;
    let second = chat.send(Uuid::now_v7(), "Hello").await?;
    let settled = chat.settled(second.id).await?;
    assert_eq!(
        settled.status,
        MessageStatus::Completed,
        "{}",
        settled.error
    );
    assert!(chat.scope.active_messages().await?.is_empty());
    Ok(())
}
