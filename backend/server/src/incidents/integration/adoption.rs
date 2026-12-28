use super::*;
use airstrike_core::programs::retry_limit;
use airstrike_model::{Program, TargetDetail};

async fn save(scope: &Scope, base: &TargetDetail, next: Definition) -> Result<TargetDetail> {
    crate::validate_edit(base.target.access, &base.definition, &next)?;
    let request = SaveDefinition {
        revision: base.target.revision,
        definition: next,
        reason: "Test the reviewed recovery clone".into(),
    };
    scope
        .save_definition(&Command::new("save", Uuid::now_v7(), &request)?, &request)
        .await
}

#[tokio::test]
async fn review_clone_can_be_adopted_activated_and_rolled_back_only_in_later_revisions()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_receipt(Observation {
        state: ObservationState::Error,
        data: json!({"transport":"not_connected"}),
        ..Default::default()
    })
    .await?
    else {
        return Ok(());
    };
    let original = f.scope.run(f.incident.run_id).await?;
    let base = f.scope.detail().await?;
    f.simulator
        .answer("Adopt the first-step connection check after review.")?;
    f.act(IncidentCommand::Review, "").await?;
    let item = f.settled().await?;
    let facts = item
        .actions
        .iter()
        .find(|e| e.actor == "AirStrike")
        .unwrap();
    let draft: Program = serde_json::from_str(facts.note.lines().last().unwrap())?;
    assert!(!draft.active);
    assert_eq!(facts.target_revision, base.target.revision);
    assert_eq!(f.scope.detail().await?, base);
    assert!(item.proposal.is_empty());

    let mut proposed = base.definition.clone();
    proposed.programs.push(draft);
    let staged = save(&f.scope, &base, proposed).await?;
    assert_eq!(retry_limit(&staged.definition, "smoke"), 0);
    let mut activation = staged.definition.clone();
    activation.programs[0].active = true;
    assert!(matches!(
        save(&f.scope, &base, activation.clone()).await,
        Err(Error::Conflict(_))
    ));
    let activated = save(&f.scope, &staged, activation).await?;
    assert_eq!(retry_limit(&activated.definition, "smoke"), 1);

    // A new plan recovers once. Replay never dispatches work to a live Host.
    let plan = planner::compile(&activated, &Default::default()).map_err(anyhow::Error::msg)?;
    let mut next = execution::create(plan, "tester").map_err(anyhow::Error::msg)?;
    let receipt = &original.jobs[0].trials[0].attempts[0].observations[0];
    for _ in 0..2 {
        let work = execution::admit(&mut next, &[])
            .map_err(anyhow::Error::msg)?
            .unwrap();
        execution::record(&mut next, &work, receipt.clone()).map_err(anyhow::Error::msg)?;
    }
    assert!(
        execution::admit(&mut next, &[])
            .map_err(anyhow::Error::msg)?
            .is_none()
    );
    assert_eq!(next.jobs[0].trials[0].attempts.len(), 2);
    assert_eq!(f.scope.run(original.id).await?, original);
    let rollback = save(&f.scope, &activated, staged.definition).await?;
    assert_eq!(retry_limit(&rollback.definition, "smoke"), 0);
    assert_eq!(f.simulator.calls("turn/start")?.len(), 1);
    assert!(f.scope.messages(None).await?.is_empty());
    f.service.shutdown().await;
    Ok(())
}
