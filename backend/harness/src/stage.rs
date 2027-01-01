use super::{Project, checkpoint::Completed};
use airstrike_codex::{Client, Control, Event as AgentEvent, Request};
use anyhow::{Result, ensure};
use futures_util::Stream;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Progress {
        completed: usize,
        total: usize,
        message: String,
    },
    Started {
        item: String,
        thread_id: String,
        turn_id: String,
        model: String,
    },
    Finished {
        item: String,
        thread_id: String,
        turn_id: String,
        model: String,
        usage: Option<Value>,
    },
    Recovered {
        item: String,
        thread_id: String,
        turn_id: String,
        model: String,
    },
    Failed {
        item: String,
        reason: String,
    },
}

struct Active {
    id: Option<String>,
    control: mpsc::Sender<Control>,
    steered: bool,
}

#[derive(Default)]
struct State {
    spent: usize,
    recovered: usize,
    checked: BTreeSet<String>,
    stopped: bool,
    active: BTreeMap<usize, Active>,
}

/// Every clone belongs to one assignment. A new stage receives a new control boundary.
#[derive(Clone)]
pub struct Stage {
    pub name: String,
    pub project: Project,
    pub source: Option<PathBuf>,
    pub tests: PathBuf,
    pub instruction: String,
    pub evidence: Value,
    client: Client,
    checkpoints: Option<PathBuf>,
    max_turns: usize,
    events: mpsc::UnboundedSender<Event>,
    state: Arc<Mutex<State>>,
}

/// Keep the paid batches in priority order. Further batches may only
/// recover a reply saved by an earlier attempt.
pub struct CaseTurns<'a> {
    live: &'a Stage,
    saved: Option<Stage>,
}

#[derive(Debug)]
struct NoTurns;

impl std::fmt::Display for NoTurns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Agent turn budget exhausted")
    }
}

impl std::error::Error for NoTurns {}

impl CaseTurns<'_> {
    pub fn available(&self) -> bool {
        self.live.remaining() > 0 || self.saved.is_some()
    }

    pub fn batches<'a, T: Sync, R: Send + Unpin + 'a, F: Future<Output = Result<R>> + Send + 'a>(
        &'a self,
        jobs: &'a [T],
        size: usize,
        mut ask: impl FnMut(&'a Stage, &'a [T]) -> F + Send + 'a,
    ) -> impl Stream<Item = (&'a [T], Option<Result<R>>)> + Unpin + Send + 'a {
        let turns = self.live.remaining();
        let batches = jobs.chunks(size).enumerate().map(move |(i, batch)| {
            let worker = if i < turns {
                Some(self.live)
            } else {
                self.saved.as_ref()
            };
            let turn = worker.map(|stage| ask(stage, batch));
            async move {
                let Some(turn) = turn else {
                    return (batch, None);
                };
                match turn.await {
                    Err(e) if e.is::<NoTurns>() => (batch, None),
                    result => (batch, Some(result)),
                }
            }
        });
        super::ordered(self.live.project.parallel, batches)
    }
}

struct Slot {
    state: Arc<Mutex<State>>,
    key: usize,
}

impl Slot {
    // Retire the turn under the same lock as steering. A steer cannot slip
    // between checking its original inputs and releasing the slot.
    fn finish(self) -> bool {
        self.state
            .lock()
            .unwrap()
            .active
            .remove(&self.key)
            .is_some_and(|worker| !worker.steered)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.state.lock().unwrap().active.remove(&self.key);
    }
}

impl Stage {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: impl Into<String>,
        project: Project,
        source: Option<PathBuf>,
        tests: PathBuf,
        instruction: String,
        evidence: Value,
        client: Client,
        max_turns: usize,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        Self {
            name: name.into(),
            project,
            source,
            tests,
            instruction,
            evidence,
            client,
            checkpoints: None,
            max_turns,
            events,
            state: Default::default(),
        }
    }

    /// The controller owns this private directory for one workflow and stage.
    pub fn with_checkpoints(mut self, directory: PathBuf) -> Self {
        self.checkpoints = Some(directory);
        self
    }

    pub fn recovered(&self) -> usize {
        self.state.lock().unwrap().recovered
    }

    pub fn case_turns(&self) -> CaseTurns<'_> {
        // Snapshot availability before this attempt saves anything. An empty
        // directory should never cause prompts for out-of-budget batches.
        let saved = self
            .checkpoints
            .as_ref()
            .and_then(|dir| dir.read_dir().ok()?.next()?.ok())
            .map(|_| Self {
                max_turns: 0,
                ..self.clone()
            });
        CaseTurns { live: self, saved }
    }

    fn checkpoint(&self, request: &Request) -> Option<PathBuf> {
        let directory = self.checkpoints.as_ref()?;
        let key = request.checkpoint_key();
        // A repeated request in the same attempt can be a correction.
        self.state
            .lock()
            .unwrap()
            .checked
            .insert(key.clone())
            .then(|| directory.join(key))
    }

    pub fn progress(&self, completed: usize, total: usize, message: impl Into<String>) {
        let _ = self.events.send(Event::Progress {
            completed,
            total,
            message: message.into(),
        });
    }

    pub fn remaining(&self) -> usize {
        self.max_turns.saturating_sub(self.spent())
    }
    pub fn spent(&self) -> usize {
        self.state.lock().unwrap().spent
    }
    pub fn stopped(&self) -> bool {
        self.state.lock().unwrap().stopped
    }

    /// Include workers still opening an app-server thread. Reject any completion after stop.
    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.stopped = true;
        for worker in state.active.values() {
            let _ = worker.control.try_send(Control::Interrupt);
        }
    }

    /// No message can follow a selection into a later turn.
    pub fn steer_active(&self, expected_turn_ids: &[String], text: &str) -> Result<()> {
        ensure!(
            !text.trim().is_empty(),
            "A steering instruction is required"
        );
        let mut state = self.state.lock().unwrap();
        let mut ids: Vec<_> = state
            .active
            .values()
            .filter_map(|active| active.id.as_ref())
            .collect();
        let mut expected: Vec<_> = expected_turn_ids.iter().collect();
        ids.sort();
        expected.sort();
        ensure!(
            !state.stopped && !ids.is_empty() && expected == ids,
            "The active turns changed. Refresh before steering."
        );
        let mut sends = Vec::new();
        for worker in state.active.values_mut() {
            if let Some(id) = &worker.id {
                // Leave a slot for a stop request.
                ensure!(
                    worker.control.capacity() > 1,
                    "The turn has pending instructions"
                );
                sends.push((id, worker.control.try_reserve()?, &mut worker.steered));
            }
        }
        for (id, slot, steered) in sends {
            *steered = true;
            slot.send(Control::Steer {
                expected_turn_id: id.clone(),
                text: text.to_owned(),
            });
        }
        Ok(())
    }

    pub fn active_turns(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap()
            .active
            .values()
            .filter_map(|active| active.id.clone())
            .collect()
    }

    pub fn steer(&self, text: &str) -> Result<()> {
        self.steer_active(&self.active_turns(), text)
    }

    fn reserve(&self, control: mpsc::Sender<Control>) -> Result<Slot> {
        let mut state = self.state.lock().unwrap();
        ensure!(!state.stopped, "Stage stopped");
        ensure!(state.spent < self.max_turns, NoTurns);
        state.spent += 1;
        let key = state.spent;
        state.active.insert(
            key,
            Active {
                id: None,
                control,
                steered: false,
            },
        );
        Ok(Slot {
            state: self.state.clone(),
            key,
        })
    }

    fn prompt(&self, item: &str, methods: &Value, work: &Value) -> Result<String> {
        Ok(format!(
            "Authorized project\n{}\nStage\n{}\nRelevant methods\n{}\nWork item\n{}",
            serde_json::to_string(&self.project)?,
            json!({"role":self.name,"user_request":self.instruction}),
            methods,
            json!({"id":item,"inputs":work})
        ))
    }

    fn notify(&self, slot: &Slot, item: &str, event: AgentEvent) {
        let event = match event {
            AgentEvent::Started {
                thread_id,
                turn_id,
                model,
            } => {
                if let Some(active) = self.state.lock().unwrap().active.get_mut(&slot.key) {
                    active.id = Some(turn_id.clone());
                }
                Event::Started {
                    item: item.into(),
                    thread_id,
                    turn_id,
                    model,
                }
            }
            // Intermediate text is never evidence or a durable decision.
            AgentEvent::Delta { .. } => return,
            AgentEvent::Rerouted { model } => Event::Failed {
                item: item.into(),
                reason: format!("Unexpected model {model}"),
            },
            AgentEvent::SteerRejected { reason } => Event::Failed {
                item: item.into(),
                reason: format!("Steering rejected: {reason}"),
            },
        };
        let _ = self.events.send(event);
    }

    /// One isolated turn. The stage owns the response schema and domain validation.
    pub async fn ask(
        &self,
        item: &str,
        instructions: &str,
        methods: &Value,
        work: &Value,
        schema: &Value,
    ) -> Result<Value> {
        let request =
            Request::new(instructions, self.prompt(item, methods, work)?).schema(schema.clone());
        let checkpoint = self.checkpoint(&request);
        if let Some(path) = &checkpoint
            && let Some(reply) = Completed::recover(path, &request)
        {
            let mut state = self.state.lock().unwrap();
            ensure!(!state.stopped, "Stage stopped before delivery");
            state.recovered += 1;
            let _ = self.events.send(Event::Recovered {
                item: item.into(),
                thread_id: reply.thread_id,
                turn_id: reply.turn_id,
                model: reply.model,
            });
            return Ok(reply.value);
        }
        let (commands, controls) = mpsc::channel(8);
        let slot = self.reserve(commands)?;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let role = match self.name.as_str() {
            "understand" => "Product discovery",
            "inspect" => "Existing tests",
            "scope" => "Test planning",
            "describe" => "Test design",
            "implement" => "Test implementation",
            "maintain" => "Maintenance",
            other => other,
        };
        let client = self
            .client
            .clone()
            .named(&format!("{} · {role} · {item}", self.project.name));
        let turn = client.run_controlled(request, Some(tx), Some(controls));
        tokio::pin!(turn);
        let outcome = loop {
            tokio::select! {
                event=rx.recv()=>match event {
                    Some(event)=>self.notify(&slot,item,event),
                    None=>break turn.await,
                },
                result=&mut turn=>break result,
            }
        };
        while let Ok(event) = rx.try_recv() {
            self.notify(&slot, item, event);
        }
        let unsteered = slot.finish();
        let result = outcome.and_then(|reply| {
            ensure!(!self.stopped(), "Stage stopped before delivery");
            let value = reply
                .json
                .ok_or_else(|| anyhow::anyhow!("The turn did not return a structured record"))?;
            let completed = Completed {
                thread_id: reply.thread_id,
                turn_id: reply.turn_id,
                model: reply.model,
                value,
            };
            if unsteered
                && let Some(path) = &checkpoint
                && completed.save(path).is_err()
            {
                tracing::warn!("Could not checkpoint a completed agent reply");
            }
            let _ = self.events.send(Event::Finished {
                item: item.into(),
                thread_id: completed.thread_id,
                turn_id: completed.turn_id,
                model: completed.model,
                usage: reply.usage,
            });
            Ok(completed.value)
        });
        if let Err(error) = &result {
            let _ = self.events.send(Event::Failed {
                item: item.into(),
                reason: error.to_string(),
            });
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Output;
    use std::fs;

    fn stage(path: &std::path::Path, turns: usize) -> Stage {
        Stage::new(
            "scope",
            Project::default(),
            None,
            path.to_owned(),
            "small scope".into(),
            Value::Null,
            Client::new(path),
            turns,
            mpsc::unbounded_channel().0,
        )
    }

    #[test]
    fn never_redirect_a_stale_steer() {
        let dir = tempfile::tempdir().unwrap();
        let stage = stage(dir.path(), 2);
        let (tx, mut rx) = mpsc::channel(3);
        let slot = stage.reserve(tx).unwrap();
        stage.notify(
            &slot,
            "a",
            AgentEvent::Started {
                thread_id: "thread".into(),
                turn_id: "current".into(),
                model: "model".into(),
            },
        );
        assert_eq!(stage.active_turns(), ["current"]);
        assert!(stage.steer_active(&["stale".into()], "one").is_err());
        assert!(rx.try_recv().is_err());
        stage.steer_active(&["current".into()], "two").unwrap();
        assert!(
            matches!(rx.try_recv(),Ok(Control::Steer{expected_turn_id,text}) if expected_turn_id=="current" && text=="two")
        );
        stage.clone().stop();
        assert!(matches!(rx.try_recv(), Ok(Control::Interrupt)));
        assert!(!slot.finish());
        assert!(stage.reserve(mpsc::channel(2).0).is_err());
        assert!(stage.stopped());
    }

    #[tokio::test]
    async fn recover_a_later_batch_without_spending_a_correction_turn() -> Result<()> {
        use futures_util::StreamExt;

        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let retry = |turns| {
            let mut ctx = stage(path, turns).with_checkpoints(path.to_owned());
            ctx.project.parallel = 2;
            ctx.client = Client::new(path).program(path.join("missing-app-server"));
            ctx
        };
        let schema = json!({"type":"integer"});
        let jobs: Vec<_> = (0..12).collect();
        let save = |batch: &[i32]| -> Result<()> {
            let prompt = retry(2).prompt("batch", &Value::Null, &json!(batch))?;
            let key = Request::new("plan", prompt)
                .schema(schema.clone())
                .checkpoint_key();
            Completed {
                thread_id: "thread".into(),
                turn_id: "turn".into(),
                model: airstrike_codex::MODEL.into(),
                value: json!(batch[0]),
            }
            .save(&path.join(key))
        };
        let run = async |ctx: &Stage, jobs: &[i32]| {
            let schema = &schema;
            ctx.case_turns()
                .batches(jobs, 6, |stage, batch| async move {
                    stage
                        .ask("batch", "plan", &Value::Null, &json!(batch), schema)
                        .await
                })
                .map(|(_, reply)| reply)
                .collect::<Vec<_>>()
                .await
        };
        assert!(!retry(0).case_turns().available());
        // The second turn completed before an interruption. Only one
        // paid turn remains, for the unfinished first batch.
        save(&jobs[6..])?;
        let ctx = retry(1);
        let rows = run(&ctx, &jobs).await;
        assert!(matches!(rows[0], Some(Err(_))));
        assert!(matches!(&rows[1], Some(Ok(value)) if value == 6));
        assert_eq!((ctx.spent(), ctx.recovered()), (1, 1));

        let ctx = retry(0);
        let rows = run(&ctx, &jobs).await;
        assert!(rows[0].is_none());
        assert!(matches!(&rows[1], Some(Ok(value)) if value == 6));
        assert_eq!((ctx.spent(), ctx.recovered()), (0, 1));

        // A free first batch does not promote unrelated work over corrections.
        save(&jobs[..6])?;
        let ctx = retry(1);
        let mut changed = jobs.clone();
        changed[11] += 1;
        let rows = run(&ctx, &changed).await;
        assert!(matches!(&rows[0], Some(Ok(value)) if value == 0));
        assert!(rows[1].is_none());
        assert_eq!((ctx.remaining(), ctx.recovered()), (1, 1));
        Ok(())
    }

    #[tokio::test]
    async fn recover_only_identical_work_before_reserving_a_turn() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let retry = || stage(path, 0).with_checkpoints(path.to_owned());
        let schema = json!({"type":"integer"});
        let prompt = stage(path, 12).prompt("a", &Value::Null, &Value::Null)?;
        let key = Request::new("plan", prompt)
            .schema(schema.clone())
            .checkpoint_key();
        let saved = Completed {
            thread_id: "thread".into(),
            turn_id: "turn".into(),
            model: airstrike_codex::MODEL.into(),
            value: json!(42),
        };
        saved.save(&path.join(key))?;
        let ask = async |s: &Stage| {
            s.ask("a", "plan", &Value::Null, &Value::Null, &schema)
                .await
        };
        let mut worker = retry();
        let (tx, mut rx) = mpsc::unbounded_channel();
        worker.events = tx;
        assert_eq!(ask(&worker).await?, saved.value);
        assert!(
            matches!(rx.try_recv(), Ok(Event::Recovered { item, thread_id, turn_id, model })
            if item == "a" && thread_id == saved.thread_id && turn_id == saved.turn_id && model == saved.model)
        );
        assert_eq!((worker.spent(), worker.clone().recovered()), (0, 1));
        assert!(ask(&worker).await.is_err()); // Same-attempt correction.
        assert!(ask(&stage(path, 0)).await.is_err()); // No recovery by default.
        let stopped = retry();
        stopped.stop();
        assert!(ask(&stopped).await.is_err());
        assert_eq!(stopped.recovered(), 0);
        let mut changed = retry();
        changed.project.source_revision = "new".into();
        assert!(ask(&changed).await.is_err());
        let mut changed = retry();
        changed.project.test_revision = "new".into();
        assert!(ask(&changed).await.is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "one synthetic assignment on the local Codex proxy"]
    async fn live_recovery_reuses_a_completed_turn_without_codex() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let replies = tempfile::tempdir()?;
        let ask = async |turns| {
            let worker = stage(directory.path(), turns).with_checkpoints(replies.path().to_owned());
            let value = worker
                .ask(
                    "a",
                    "Return exactly the object from inputs.",
                    &Value::Null,
                    &json!({"ok":true}),
                    &json!({
                        "type":"object", "properties":{"ok":{"type":"boolean"}},
                        "required":["ok"],"additionalProperties":false
                    }),
                )
                .await?;
            Ok::<_, anyhow::Error>((value, worker.spent(), worker.recovered()))
        };
        assert_eq!(ask(1).await?, (json!({"ok":true}), 1, 0));
        assert_eq!(ask(0).await?, (json!({"ok":true}), 0, 1));
        Ok(())
    }

    #[test]
    fn budget_is_shared_even_after_slot_drop() {
        let dir = tempfile::tempdir().unwrap();
        let stage = stage(dir.path(), 1);
        let worker = stage.clone();
        drop(stage.reserve(mpsc::channel(2).0).unwrap());
        assert_eq!(worker.remaining(), 0);
        assert!(worker.reserve(mpsc::channel(2).0).is_err());
        assert!(worker.state.lock().unwrap().active.is_empty());
    }

    #[test]
    fn asset_access_does_not_expose_host_or_run_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("snapshot");
        fs::create_dir_all(path.join("cases"))?;
        fs::create_dir_all(path.join("runs"))?;
        fs::write(path.join("cases/one.json"), "1")?;
        fs::write(path.join("runs/log"), "secret")?;
        let worker = stage(&path, 1);
        assert_eq!(worker.json::<u32>("cases/one.json")?, 1);
        assert_eq!(worker.list("cases")?, ["cases/one.json"]);
        assert!(worker.list("runs").is_err());
        assert!(worker.read("cases/../runs/log").is_err());
        assert!(worker.read("runs/log").is_err());
        assert!(
            !worker
                .prompt("test", &Value::Null, &Value::Null)?
                .contains(path.to_str().unwrap())
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(path.join("runs"), path.join("unexpected"))?;
            assert!(worker.read("unexpected/log").is_err());
        }
        let mut output = Output::default();
        output.put_json("cases/one.json", &1)?;
        assert!(output.put_json("cases/one.json", &2).is_err());
        assert_eq!(output.files["cases/one.json"], "1\n");
        Ok(())
    }
}
