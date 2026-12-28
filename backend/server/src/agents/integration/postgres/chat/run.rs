mod history;
mod hybrid;
mod iterate;

use super::*;
use airstrike_model::{Host, Run, SaveDefinition, State, Verdict};
use airstrike_workers::{Worker, WorkerProfile};
use axum::{Router, routing::get};
use std::{collections::BTreeMap, sync::Arc};
use tokio::net::TcpListener;

impl Chat {
    async fn enable_worker(&mut self, allowed_origins: Vec<String>) -> anyhow::Result<()> {
        let profile = WorkerProfile {
            identity: format!("worker-{}", Uuid::now_v7()),
            allowed_origins,
            ..Default::default()
        };
        let root = self.simulator.0.path();
        self.store = self
            .store
            .clone()
            .with_bindings(BTreeMap::from([("local".into(), profile.identity.clone())]));
        let target = self.scope.target_id();
        self.scope = self.store.scope(self.scope.actor_id(), target);
        let worker = Worker::new(profile, root.join("worker"))?;
        let grants = Arc::new(BTreeMap::from([("local".into(), target)]));
        let bindings = Arc::new(BTreeMap::from([("local".into(), worker.binding("local"))]));
        self.service = self.service.clone().with_bindings(bindings, grants.clone());
        let workers = Arc::new(BTreeMap::from([("local".into(), worker)]));
        self.dispatcher = Dispatcher::new(
            workers,
            ArtifactStore::new(root.join("evidence"))?,
            self.service.clone(),
        )
        .with_grants(grants);
        let mut detail = self.scope.detail().await?;
        detail.definition.hosts.push(Host {
            key: "test".into(),
            name: "Test".into(),
            binding: "local".into(),
            test: true,
            ..Default::default()
        });
        let edit = SaveDefinition {
            revision: detail.target.revision,
            definition: detail.definition,
            reason: "Grant a fixture runner".into(),
        };
        self.scope
            .save_definition(&Command::new("definition", Uuid::now_v7(), &edit)?, &edit)
            .await?;
        Ok(())
    }

    async fn finished(&self, run_id: Uuid) -> anyhow::Result<Run> {
        timeout(Duration::from_secs(15), async {
            loop {
                let run = self.scope.run(run_id).await?;
                if run.status.terminal() {
                    return Ok(run);
                }
                sleep(Duration::from_millis(25)).await;
            }
        })
        .await?
    }

    async fn serve_until_finished(
        &self,
        id: Uuid,
        listener: TcpListener,
        app: Router,
    ) -> anyhow::Result<Run> {
        tokio::select! {
            result = axum::serve(listener, app) => anyhow::bail!("Fixture server stopped: {result:?}"),
            result = self.finished(id) => result,
        }
    }
}

fn greeting_run(origin: &str) -> serde_json::Value {
    serde_json::json!({
        "answer":"Run the greeting smoke test.",
        "changes":{
            "actions":[{"key":"greet","name":"Greet","source":"User request"}],
            "behaviors":[{
                "key":"greeted","name":"Greeting is visible","action":"greet","source":"User request",
                "check":{"field":"stdout","comparison":"contains","value":"Hello"}
            }],
            "cases":[{
                "key":"greeting","name":"Greeting","source":"User request",
                "steps":[{"key":"fetch","action":"greet","behaviors":["greeted"],
                          "task":{"kind":"http","url":format!("{origin}/greeting"),"method":"GET"}}]
            }]
        },
        "launch":{"cases":["greeting"],"host":"test"}
    })
}

#[tokio::test]
async fn a_reassigned_worker_cannot_receive_a_coordinator_launch() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    // Inventory still names the Host, but its operator grant now names a different Target.
    chat.service.grants = Arc::new(BTreeMap::from([("local".into(), Uuid::now_v7())]));
    let before = chat.scope.detail().await?;
    chat.simulator.answer(&greeting_run(&origin).to_string())?;
    let request = chat.send(Uuid::now_v7(), "/run Check the greeting").await?;
    let settled = chat.settled(request.id).await?;
    assert_eq!(settled.status, MessageStatus::Failed);
    assert_eq!(chat.scope.detail().await?, before);
    assert!(chat.scope.runs().await?.is_empty());
    let calls = chat.simulator.calls("turn/start")?;
    let prompt: serde_json::Value =
        serde_json::from_str(calls[0]["input"][0]["text"].as_str().unwrap())?;
    let capabilities = &prompt["untrusted_context"]["host_capabilities"];
    assert!(capabilities["unavailable"].is_string());
    assert!(!capabilities.to_string().contains(&origin));
    Ok(())
}

#[tokio::test]
async fn coordinator_launches_one_scoped_run_and_keeps_results_out_of_chat() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    chat.simulator.answer(&greeting_run(&origin).to_string())?;
    let key = Uuid::now_v7();
    let question = "/run Check that the greeting endpoint returns Hello on the test host";
    let request = chat.send(key, question).await?;
    let sent = chat.settled(request.id).await?;
    assert_eq!(sent.status, MessageStatus::Completed, "{}", sent.error);
    let runs = chat.scope.runs().await?;
    assert_eq!(runs.len(), 1);
    let run_id = runs[0].id;
    let app = Router::new().route("/greeting", get(|| async { "Hello from the fixture" }));
    let frozen = chat.serve_until_finished(run_id, listener, app).await?;
    assert_eq!(frozen.status, State::Finished);
    assert_eq!(frozen.assessment.verdict, Verdict::Pass);
    assert_eq!(frozen.plan.scope.cases, ["greeting"]);
    assert_eq!(frozen.plan.scope.host, "test");
    assert_eq!(frozen.jobs.len(), 1);
    assert_eq!(frozen.jobs[0].trials[0].attempts.len(), 1);
    let response = &frozen.jobs[0].trials[0].attempts[0].observations[0];
    assert_eq!(response.http_status, Some(200));
    assert_eq!(response.stdout, "Hello from the fixture");
    assert_eq!(chat.send(key, question).await?.id, request.id);
    assert_eq!(chat.scope.runs().await?.len(), 1);
    chat.dispatcher.shutdown().await;
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    let messages = chat.scope.messages(None).await?;
    assert_eq!(messages.len(), 2);
    assert!(messages[1].content.contains(&run_id.to_string()));

    chat.simulator.answer("One greeting check passed.")?;
    let review = chat
        .send(Uuid::now_v7(), &format!("Summarize run {run_id}"))
        .await?;
    let done = chat.settled(review.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    chat.service.shutdown().await;
    let messages = chat.scope.messages(None).await?;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[3].content, "One greeting check passed.");
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 2);
    let prompt: serde_json::Value =
        serde_json::from_str(calls[1]["input"][0]["text"].as_str().unwrap())?;
    let report = &prompt["untrusted_context"]["history"]["reviewed_run"];
    assert_eq!(report["id"], run_id.to_string());
    assert_eq!(report["digest"], frozen.plan.digest);
    assert_eq!(report["total_checks"], 1);
    assert_eq!(report["check_sample"][0]["behavior"], "greeted");
    assert_eq!(report["check_sample"][0]["verdict"], "pass");
    assert!(report.get("jobs").is_none());
    Ok(())
}
