//! Opt in with the two disposable database URLs used by the storage tests.
//! The local worker is probed. Receipts are supplied after admission without
//! making an HTTP request or delivering work to the Target.

use super::*;
use crate::agents::{
    defaults,
    integration::{Simulator, postgres::project},
};
use airstrike_core::{execution, planner};
use airstrike_model::{Definition, IncidentStatus, Observation, ObservationState, SaveDefinition};
use airstrike_workers::WorkerProfile;
use serde_json::json;
use tempfile::TempDir;

mod adoption;
mod inspection;

struct Fixture {
    service: Incidents,
    store: airstrike_storage::Store,
    scope: Scope,
    incident: Incident,
    simulator: Simulator,
    _dir: TempDir,
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        Self::with_receipt(Observation {
            state: ObservationState::Uncertain,
            message: "Worker receipt lost".into(),
            ..Default::default()
        })
        .await
    }

    async fn with_receipt(mut receipt: Observation) -> anyhow::Result<Option<Self>> {
        let Some((scope, store)) = project().await? else {
            return Ok(None);
        };
        let identity = Uuid::now_v7().to_string();
        let store = store.with_bindings(BTreeMap::from([("local".into(), identity.clone())]));
        let scope = store.scope(scope.actor_id(), scope.target_id());
        let mut definition: Definition = serde_json::from_value(json!({
            "hosts":[{"key":"test","name":"Local","binding":"local","test":true}],
            "actions":[{"key":"open","name":"Open"}],
            "behaviors":[{"key":"response","name":"Responded","action":"open","check":{"field":"http_status","value":"200"}}],
            "cases":[{"key":"smoke","name":"Smoke","steps":[{"key":"first","action":"open","behaviors":["response"],"task":{"kind":"http","url":"https://example.com/health","method":"GET"}}]}]
        }))?;
        definition.agents = defaults();
        let save = SaveDefinition {
            revision: 1,
            reason: "Add dedicated test host".into(),
            definition,
        };
        let cmd = Command::new("save", Uuid::now_v7(), &save)?;
        let detail = scope.save_definition(&cmd, &save).await?;
        let plan = planner::compile(&detail, &Default::default()).map_err(anyhow::Error::msg)?;
        let run = execution::create(plan, "tester").map_err(anyhow::Error::msg)?;
        let cmd = Command::new("run", Uuid::now_v7(), &run.plan.digest)?;
        scope.create_run(&cmd, detail.target.revision, &run).await?;
        let uncertain = receipt.state == ObservationState::Uncertain;
        let run = scope
            .update_run(run.id, None, |run| {
                let work = execution::admit(run, &[])
                    .map_err(Error::Invalid)?
                    .expect("ready test worker");
                receipt.step = work.step.key.clone();
                receipt.observed_at = Utc::now();
                execution::record(run, &work, receipt).map_err(Error::Invalid)?;
                Ok(None)
            })
            .await?;
        assert_eq!(run.jobs[0].quarantined, uncertain);
        let incident = scope
            .create_incident(&Incident {
                id: Uuid::now_v7(),
                target_id: scope.target_id(),
                revision: 1,
                run_id: run.id,
                job_id: Some(run.jobs[0].id),
                title: "Execution interrupted".into(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
                ..Default::default()
            })
            .await?;
        let dir = tempfile::tempdir()?;
        let worker = Worker::new(
            WorkerProfile {
                identity,
                ..Default::default()
            },
            dir.path().to_owned(),
        )?;
        let simulator = Simulator::new()?;
        let service = Incidents::new(
            simulator.service(scope.target_id()),
            Arc::new(BTreeMap::from([("local".into(), worker)])),
        );
        Ok(Some(Self {
            service,
            store,
            scope,
            incident,
            simulator,
            _dir: dir,
        }))
    }

    async fn act(&self, command: IncidentCommand, note: &str) -> Result<Incident> {
        let input = IncidentAction {
            revision: self.scope.incident(self.incident.id).await?.revision,
            command,
            note: note.into(),
        };
        let cmd = Command::new("action", Uuid::now_v7(), &input)?;
        self.service
            .apply(self.scope.clone(), "tester", self.incident.id, &cmd, input)
            .await
    }
}

#[tokio::test]
async fn automatic_investigation_requires_target_opt_in_and_outlives_the_dispatch_lease()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let job = &f.scope.run(f.incident.run_id).await?.jobs[0];
    f.simulator.hold()?;
    f.service.on_exhaustion(&f.scope, &f.incident, job);
    f.service
        .clone()
        .with_auto_investigation(f.store.clone(), [Uuid::now_v7()])
        .on_exhaustion(&f.scope, &f.incident, job);
    assert_eq!(f.settled().await?, f.incident);
    assert!(f.simulator.calls("turn/start")?.is_empty());

    let enabled = f
        .service
        .clone()
        .with_auto_investigation(f.store.clone(), [f.scope.target_id()]);
    let lease = f.scope.acquire_lease(Uuid::now_v7(), 15).await?.unwrap();
    let dispatch = f.scope.with_lease(lease);
    enabled.on_exhaustion(&dispatch, &f.incident, job);
    enabled.on_exhaustion(&dispatch, &f.incident, job);
    dispatch.release_lease().await?;
    f.simulator.wait_for_start().await?;
    enabled.shutdown().await;
    let result = f.settled().await?;
    assert_eq!(result.status, IncidentStatus::Open);
    assert!(
        result
            .actions
            .iter()
            .any(|a| a.actor.starts_with("Executor") && a.command == IncidentCommand::Investigate)
    );
    assert_eq!(f.simulator.calls("turn/start")?.len(), 1);
    assert!(f.scope.active_run(f.incident.run_id).await?.jobs[0].quarantined);
    Ok(())
}

#[tokio::test]
async fn verified_release_preserves_historical_quarantine_and_rejects_dismissal()
-> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let id = f.incident.run_id;
    assert!(matches!(
        f.act(IncidentCommand::Dismiss, "Ignore").await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        f.act(IncidentCommand::Resolve, "password=secret\nBearer private")
            .await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(f.scope.incident(f.incident.id).await?, f.incident);
    assert!(f.scope.active_run(id).await?.jobs[0].quarantined);
    let item = f
        .act(
            IncidentCommand::Resolve,
            "Verified original worker stopped and workspace restored.",
        )
        .await?;
    assert_eq!(item.status, IncidentStatus::Resolved);
    assert!(
        item.actions
            .iter()
            .any(|e| e.note.contains("Verified Host test"))
    );
    assert!(!f.scope.active_run(id).await?.jobs[0].quarantined);
    assert!(f.scope.run(id).await?.jobs[0].quarantined);
    assert!(f.scope.work().await?.is_empty());
    assert!(f.scope.messages(None).await?.is_empty());
    assert!(f.simulator.calls("turn/start")?.is_empty());
    f.service.shutdown().await;
    Ok(())
}

impl Fixture {
    async fn settled(&self) -> anyhow::Result<Incident> {
        use tokio::time::{Duration, sleep, timeout};
        timeout(Duration::from_secs(20), async {
            while !self.service.tasks.is_empty() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        Ok(self.scope.incident(self.incident.id).await?)
    }
}

#[tokio::test]
async fn solver_request_replay_does_not_resubmit_or_release_work() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    f.simulator.answer(
        &json!({
            "findings":"Receipt missing. Verify workspace.",
            "proposal":{
                "action":"Inspect workspace ownership",
                "effect":"Identify the active session",
                "risk":"Read only",
                "rollback":"Stop inspection",
                "verification":"Match the recorded session"
            }
        })
        .to_string(),
    )?;
    let input = IncidentAction {
        revision: 1,
        command: IncidentCommand::Investigate,
        note: "Check this Host.\nBearer keep-private".into(),
    };
    let cmd = Command::new("investigate", Uuid::now_v7(), &input)?;
    let send = || {
        f.service.apply(
            f.scope.clone(),
            "tester",
            f.incident.id,
            &cmd,
            input.clone(),
        )
    };
    let (first, replay) = tokio::try_join!(send(), send())?;
    assert_eq!(first, replay);
    assert_eq!(first.status, IncidentStatus::Investigating);
    let proposal = f.settled().await?;
    assert_eq!(
        proposal.status,
        IncidentStatus::AwaitingApproval,
        "{:?}",
        proposal.actions
    );
    assert!(proposal.proposal.contains("Inspect workspace ownership"));
    assert!(!serde_json::to_string(&proposal)?.contains("keep-private"));
    assert!(
        proposal
            .actions
            .iter()
            .any(|a| a.note.contains("Verified Host test"))
    );
    assert_eq!(send().await?, first);
    let approved = f
        .act(IncidentCommand::Approve, "Verified proposed scope.")
        .await?;
    assert_eq!(approved.status, IncidentStatus::Approved);
    assert!(f.scope.active_run(f.incident.run_id).await?.jobs[0].quarantined);
    assert_eq!(f.simulator.calls("turn/start")?.len(), 1);
    assert!(f.scope.messages(None).await?.is_empty());
    f.service.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn reviewer_receives_recurrence_and_remains_advisory() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    f.act(
        IncidentCommand::Resolve,
        "Verified clean workspace and no remaining process.",
    )
    .await?;
    f.simulator
        .answer("Compare a new receipt collector against healthy controls.")?;
    let accepted = f.act(IncidentCommand::Review, "").await?;
    let facts = accepted.actions.last().unwrap();
    assert_eq!(facts.actor, "AirStrike");
    assert!(facts.note.contains("1 of 1 terminal runs"));
    assert!(consultation::pending(&accepted.actions).is_some());
    let result = f.settled().await?;
    assert!(result.actions.starts_with(&accepted.actions));
    assert!(consultation::pending(&result.actions).is_none());
    assert_eq!(result.status, IncidentStatus::Resolved);
    assert!(result.proposal.is_empty());
    assert!(
        result
            .actions
            .last()
            .unwrap()
            .note
            .contains("healthy controls")
    );
    assert!(matches!(
        f.act(IncidentCommand::Review, "").await,
        Err(Error::Conflict(_))
    ));
    let calls = f.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 1);
    assert!(calls[0].to_string().contains("affected_runs"));
    assert!(f.scope.messages(None).await?.is_empty());
    f.service.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn owner_resolution_interrupts_obsolete_investigations() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    f.simulator.hold()?;
    f.act(IncidentCommand::Investigate, "").await?;
    f.simulator.wait_for_start().await?;
    let owner = f
        .act(
            IncidentCommand::Resolve,
            "Verified the original session was removed.",
        )
        .await?;
    let final_state = f.settled().await?;
    assert_eq!(final_state.status, IncidentStatus::Resolved);
    assert_eq!(final_state.resolution, owner.resolution);
    assert!(final_state.actions.starts_with(&owner.actions));
    assert_eq!(f.simulator.calls("turn/interrupt")?.len(), 1);
    f.service.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn disabling_the_solver_cancels_its_turn_and_invalidates_the_receipt() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    f.simulator.hold()?;
    let accepted = f.act(IncidentCommand::Investigate, "").await?;
    f.simulator.wait_for_start().await?;
    let mut detail = f.scope.detail().await?;
    detail
        .definition
        .agents
        .iter_mut()
        .find(|agent| agent.role == airstrike_model::AgentRole::Solver)
        .unwrap()
        .disabled = true;
    let save = SaveDefinition {
        revision: detail.target.revision,
        definition: detail.definition,
        reason: "Disable the Solver".into(),
    };
    let cmd = Command::new("save", Uuid::now_v7(), &save)?;
    f.scope.save_definition(&cmd, &save).await?;

    let result = f.settled().await?;
    assert_eq!(result.status, IncidentStatus::Open);
    assert!(result.actions.starts_with(&accepted.actions));
    assert!(
        result
            .actions
            .last()
            .unwrap()
            .note
            .contains("No recommendation")
    );
    assert!(result.proposal.is_empty());
    assert!(f.scope.active_run(f.incident.run_id).await?.jobs[0].quarantined);
    assert_eq!(f.simulator.calls("turn/interrupt")?.len(), 1);
    f.service.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn shutdown_records_interruption_without_releasing_resources() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    f.simulator.hold()?;
    let accepted = f.act(IncidentCommand::Investigate, "").await?;
    f.simulator.wait_for_start().await?;
    f.service.shutdown().await;
    let result = f.scope.incident(f.incident.id).await?;
    assert_eq!(result.status, IncidentStatus::Open);
    assert!(result.actions.starts_with(&accepted.actions));
    assert_eq!(
        result.actions.last().unwrap().request_id,
        accepted.actions.last().unwrap().request_id
    );
    assert!(result.actions.last().unwrap().note.contains("stopped"));
    assert_eq!(f.simulator.calls("turn/interrupt")?.len(), 1);
    assert!(f.scope.active_run(f.incident.run_id).await?.jobs[0].quarantined);
    Ok(())
}

#[tokio::test]
async fn restart_reconciles_only_unowned_requests_and_never_resubmits() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let request = IncidentAction {
        command: IncidentCommand::Investigate,
        revision: 1,
        note: "Inspect".into(),
    };
    let context = Context::prepare(&f.scope, &f.incident, &request, 2)
        .await?
        .unwrap();
    let cmd = Command::new("crash", Uuid::now_v7(), &request)?;
    f.scope
        .update_incident(f.incident.id, &cmd, |issue| {
            let now = Utc::now();
            decision::record(
                issue,
                "operator",
                &request,
                airstrike_model::Access::Operator,
                now,
                2,
            )?;
            context.ticket.reserve(issue, now)
        })
        .await?;
    f.service.recover(&f.scope).await?;
    let settled = f.scope.incident(f.incident.id).await?;
    assert_eq!(settled.status, IncidentStatus::Open);
    assert!(settled.actions.last().unwrap().note.contains("uncertain"));
    f.service.recover(&f.scope).await?;
    assert_eq!(f.scope.incident(f.incident.id).await?, settled);
    assert!(f.simulator.calls("turn/start")?.is_empty());
    assert!(f.scope.active_run(f.incident.run_id).await?.jobs[0].quarantined);

    f.simulator.hold()?;
    let live = f
        .act(IncidentCommand::Investigate, "New evidence from operator")
        .await?;
    f.simulator.wait_for_start().await?;
    f.service.recover(&f.scope).await?;
    assert_eq!(f.scope.incident(f.incident.id).await?, live);
    f.service.shutdown().await;
    assert_eq!(f.simulator.calls("turn/start")?.len(), 1);
    Ok(())
}
