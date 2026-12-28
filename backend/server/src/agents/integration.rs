//! Exercise Agent conversations with a local protocol simulator and isolated storage.

pub(crate) mod postgres;

use super::{Agents, defaults};
use airstrike_model::{AgentRole, Provider};
use airstrike_providers::Connection;
use serde_json::Value;
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, time::Duration};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(crate) struct Simulator(TempDir);

impl Simulator {
    pub(crate) fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let binary = dir.path().join("fake-codex");
        fs::write(dir.path().join("calls"), "")?;
        fs::write(&binary, include_str!("integration/codex.sh"))?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
        Ok(Self(dir))
    }

    pub(crate) fn service(&self, target: Uuid) -> Agents {
        let connection = Connection::Codex {
            binary: self.0.path().join("fake-codex"),
            state_dir: self.0.path().join("state"),
        };
        Agents::new(
            BTreeMap::from([((target, Provider::Codex), connection)]),
            Default::default(),
        )
    }

    pub(crate) fn answer(&self, text: &str) -> anyhow::Result<()> {
        fs::write(self.0.path().join("answer"), serde_json::to_vec(text)?)?;
        Ok(())
    }

    pub(crate) fn hold(&self) -> anyhow::Result<()> {
        fs::write(self.0.path().join("hold"), "")?;
        Ok(())
    }

    pub(crate) async fn wait_for_start(&self) -> anyhow::Result<()> {
        let marker = self.0.path().join("started");
        timeout(Duration::from_secs(10), async {
            while !marker.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        Ok(())
    }

    pub(crate) fn calls(&self, method: &str) -> anyhow::Result<Vec<Value>> {
        let mut calls = Vec::new();
        for line in fs::read_to_string(self.0.path().join("calls"))?.lines() {
            let request: Value = serde_json::from_str(line)?;
            if request["method"] == method {
                calls.push(request["params"].clone());
            }
        }
        Ok(calls)
    }
}

#[tokio::test]
async fn cancelling_an_incident_review_interrupts_the_provider_turn() -> anyhow::Result<()> {
    let simulator = Simulator::new()?;
    simulator.hold()?;
    let target = Uuid::now_v7();
    let agents = simulator.service(target);
    let reviewer = defaults()
        .into_iter()
        .find(|a| a.role == AgentRole::IncidentReviewer)
        .unwrap();
    let cancel = CancellationToken::new();
    let work = agents.consult(
        target,
        &reviewer,
        "",
        "Review recent failures",
        cancel.clone(),
    );
    tokio::pin!(work);
    tokio::select! {
        ready = simulator.wait_for_start() => ready?,
        _ = &mut work => anyhow::bail!("Review returned before interruption")
    }
    cancel.cancel();
    assert_eq!(
        timeout(Duration::from_secs(5), work).await?,
        Err(airstrike_providers::Error::Interrupted.to_string())
    );
    let interrupts = simulator.calls("turn/interrupt")?;
    assert_eq!(interrupts.len(), 1);
    assert_eq!(
        interrupts[0]["threadId"],
        simulator.calls("turn/start")?[0]["threadId"]
    );
    assert_eq!(interrupts[0]["turnId"], "fixture-turn");
    Ok(())
}

#[tokio::test]
async fn model_lookup_never_starts_a_turn_and_incidents_use_fresh_threads() -> anyhow::Result<()> {
    let simulator = Simulator::new()?;
    let target = Uuid::now_v7();
    let agents = simulator.service(target);
    let catalogs = agents.models(target).await;
    let catalog = catalogs
        .iter()
        .find(|c| c.provider == Provider::Codex)
        .unwrap();
    assert!(catalog.available, "{}", catalog.message);
    assert_eq!(catalog.version, "1.0");
    assert_eq!(catalog.models[0].id, "gpt-6.1-sol");
    assert_eq!(catalog.models[0].efforts, ["high"]);
    assert!(simulator.calls("turn/start")?.is_empty());

    simulator.answer("Investigate the worker.\nBearer private-reply")?;
    for role in [AgentRole::Solver, AgentRole::IncidentReviewer] {
        let agent = defaults().into_iter().find(|a| a.role == role).unwrap();
        let reply = agents
            .consult(
                target,
                &agent,
                "",
                "Check worker\nBearer private-prompt",
                CancellationToken::new(),
            )
            .await
            .map_err(anyhow::Error::msg)?;
        assert!(reply.contains("Investigate the worker."));
        assert!(!reply.contains("private-reply"));
    }
    assert_eq!(simulator.calls("thread/start")?.len(), 2);
    assert!(simulator.calls("thread/resume")?.is_empty());
    let turns = simulator.calls("turn/start")?;
    assert_eq!(turns.len(), 2);
    assert_ne!(turns[0]["threadId"], turns[1]["threadId"]);
    for turn in turns {
        assert!(!turn.to_string().contains("private-prompt"));
        assert_eq!(turn["effort"], "high");
    }
    Ok(())
}

#[tokio::test]
async fn missing_model_or_effort_blocks_a_consultation_before_submission() -> anyhow::Result<()> {
    let simulator = Simulator::new()?;
    let target = Uuid::now_v7();
    let agents = simulator.service(target);
    let mut solver = defaults()
        .into_iter()
        .find(|a| a.role == AgentRole::Solver)
        .unwrap();
    for (model, effort, error) in [
        (
            "unavailable",
            "high",
            airstrike_providers::Error::ModelUnavailable,
        ),
        (
            "gpt-6.1-sol",
            "unavailable",
            airstrike_providers::Error::EffortUnavailable,
        ),
    ] {
        solver.model = model.into();
        solver.effort = effort.into();
        let result = agents
            .consult(
                target,
                &solver,
                "",
                "Check worker",
                CancellationToken::new(),
            )
            .await;
        assert_eq!(result, Err(error.to_string()));
    }
    assert_eq!(simulator.calls("model/list")?.len(), 2);
    assert!(simulator.calls("thread/start")?.is_empty());
    assert!(simulator.calls("turn/start")?.is_empty());
    Ok(())
}
