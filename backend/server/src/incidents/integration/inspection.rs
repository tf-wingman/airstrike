use super::*;
use airstrike_model::LogEntry;

#[tokio::test]
async fn solver_can_read_missing_executor_events_once_without_releasing_resources()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let run = f.scope.run(f.incident.run_id).await?;
    let attempt = run.jobs[0].trials[0].attempts[0].id;
    let event = |source: &str, message: &str| LogEntry {
        run_id: run.id,
        job_id: f.incident.job_id,
        attempt_id: Some(attempt),
        step_key: "first".into(),
        level: "info".into(),
        observed_at: Utc::now(),
        source: source.into(),
        message: message.into(),
        ..Default::default()
    };
    let mut logs = vec![event("executor", "Admitted worker"); 16];
    logs.push(event("stdout", "private-worker-output"));
    logs.push(event("executor", "Delayed cancellation confirmation"));
    logs.push(event("executor", "password=sensitive-value"));
    f.scope.append_logs(run.id, &logs).await?;
    // The simulator deliberately repeats the same request on every turn.
    f.simulator.answer(
        &json!({"findings":"Was cancellation confirmed?", "inspect_attempt":attempt}).to_string(),
    )?;
    let accepted = f.act(IncidentCommand::Investigate, "").await?;
    let result = f.settled().await?;
    let calls = f.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 2);
    assert!(
        !calls[0]
            .to_string()
            .contains("Delayed cancellation confirmation")
    );
    assert!(
        calls[1]
            .to_string()
            .contains("Delayed cancellation confirmation")
    );
    assert!(result.actions.iter().any(|e| e.actor=="AirStrike" && e.note.contains("Delayed cancellation confirmation")));
    for data in [
        serde_json::to_string(&result)?,
        serde_json::to_string(&calls)?,
    ] {
        assert!(!data.contains("private-worker-output"));
        assert!(!data.contains("sensitive-value"));
    }
    assert_eq!(result.revision, accepted.revision + 2);
    assert!(consultation::pending(&result.actions).is_none());
    assert_eq!(result.status, IncidentStatus::Open);
    assert_eq!(f.scope.run(run.id).await?, run);
    assert!(f.scope.active_run(run.id).await?.jobs[0].quarantined);
    f.service.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn unknown_attempts_and_complete_samples_do_not_get_another_turn() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let run = f.scope.run(f.incident.run_id).await?;
    let known = run.jobs[0].trials[0].attempts[0].id;
    for (attempt, reason) in [
        (Uuid::now_v7(), "Inspection denied"),
        (known, "already covers"),
    ] {
        f.simulator
            .answer(&json!({"findings":"Inspect", "inspect_attempt":attempt}).to_string())?;
        f.act(IncidentCommand::Investigate, reason).await?;
        let result = f.settled().await?;
        assert!(result.actions.last().unwrap().note.contains(reason));
    }
    assert_eq!(f.simulator.calls("turn/start")?.len(), 2);
    f.service.shutdown().await;
    Ok(())
}
