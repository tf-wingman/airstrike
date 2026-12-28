use super::*;

#[tokio::test]
async fn interrupt_while_waiting_leaves_the_accepted_run_alone() -> anyhow::Result<()> {
    let Some(cycle) = exercise(improve, async |chat| {
        chat.service.interrupt(&chat.scope, "coordinator").await?;
        Ok(())
    })
    .await?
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
        MessageStatus::Interrupted,
        "{}",
        settled.error
    );
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, State::Finished);
    assert_eq!(chat.scope.detail().await?.target.revision, 3);
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert!(chat.simulator.calls("thread/resume")?.is_empty());
    assert!(chat.scope.active_messages().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn interrupt_during_review_cancels_the_provider_and_prevents_a_child() -> anyhow::Result<()> {
    let Some(cycle) = with_review_control(
        improve,
        async |chat| chat.simulator.hold(),
        async |chat, _| {
            chat.simulator.wait_for_start().await?;
            let turns = chat.scope.active_messages().await?;
            assert_eq!(turns.len(), 1);
            // Once the provider is contacted, the old wait cannot be resumed.
            assert!(chat.scope.waiting_iteration(turns[0].id).await?.is_none());
            chat.service.interrupt(&chat.scope, "coordinator").await?;
            Ok(())
        },
    )
    .await?
    else {
        return Ok(());
    };
    assert_eq!(cycle.settled.status, MessageStatus::Interrupted);
    assert_eq!(cycle.runs.len(), 1);
    assert_eq!(cycle.chat.scope.detail().await?.target.revision, 3);
    let turns = cycle.chat.simulator.calls("turn/start")?;
    let interrupts = cycle.chat.simulator.calls("turn/interrupt")?;
    assert_eq!(turns.len(), 2);
    assert_eq!(interrupts.len(), 1);
    assert_eq!(interrupts[0]["threadId"], turns[1]["threadId"]);
    Ok(())
}

#[tokio::test]
async fn a_new_working_revision_cancels_review_before_resuming_the_thread() -> anyhow::Result<()> {
    let Some(cycle) = exercise(improve, async |chat| {
        let mut current = chat.scope.detail().await?;
        current.definition.actions[0].name = "User corrected greeting".into();
        let change = SaveDefinition {
            revision: current.target.revision,
            definition: current.definition,
            reason: "Clarify action".into(),
        };
        let cmd = Command::new("definition", Uuid::now_v7(), &change)?;
        chat.scope.save_definition(&cmd, &change).await?;
        Ok(())
    })
    .await?
    else {
        return Ok(());
    };
    let Cycle {
        chat,
        settled,
        runs,
    } = cycle;
    assert_eq!(settled.status, MessageStatus::Failed, "{}", settled.error);
    assert_eq!(runs.len(), 1);
    let current = chat.scope.detail().await?;
    assert_eq!(current.target.revision, 4);
    assert_eq!(
        current.definition.actions[0].name,
        "User corrected greeting"
    );
    assert_eq!(current.definition.behaviors.len(), 1);
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert!(chat.simulator.calls("thread/resume")?.is_empty());
    Ok(())
}
