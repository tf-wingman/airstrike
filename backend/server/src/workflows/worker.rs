//! Claims are durable before any worker starts. A replacement assignment gets
//! a new ID, so a stopped or disconnected worker cannot publish a late result.
use super::{
    checkpoints, input,
    proposal::{self, Proposal},
    state::{Assignment, Kind, Status},
    store::{self, Workflow},
};
use crate::{App, Error, Result};
use airstrike_discovery::redact;
use airstrike_harness::{Event, Output, Stage};
use airstrike_repo::Repo;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::{Mutex, mpsc};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct Registry(Arc<Mutex<HashMap<Uuid, Stage>>>);

impl Registry {
    pub(super) async fn active(&self, id: Uuid) -> Option<Stage> {
        self.0.lock().await.get(&id).cloned()
    }
}

#[derive(Clone, Copy, sqlx::FromRow)]
struct Job {
    project_id: Uuid,
    workflow_id: Uuid,
    id: Uuid,
}

pub(super) fn launch(app: App, flow: &Workflow, ids: Vec<Uuid>) {
    for id in ids {
        let app = app.clone();
        let job = Job {
            project_id: flow.project_id,
            workflow_id: flow.id,
            id,
        };
        tokio::spawn(async move {
            // A task panic must not leave the assignment claimed forever.
            let result = tokio::spawn(job.run(app.clone())).await;
            let stage = app.workflows.0.lock().await.remove(&id);
            let message = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => redact(&error.to_string()),
                Err(_) => "The worker exited unexpectedly.".into(),
            };
            if let Some(stage) = stage {
                stage.stop();
            }
            if let Err(error) = job.reconcile(&app, Status::Failed, &message).await {
                tracing::error!(%id, %error, "Could not save the interrupted assignment");
            }
        });
    }
}

/// On startup, recover a completed Git handoff. Never replay an interrupted
/// Codex turn. The user can retry an unfinished assignment after review.
pub(crate) async fn start(app: App) -> anyhow::Result<()> {
    let jobs = sqlx::query_as::<_, Job>(
        "SELECT w.project_id,w.id AS workflow_id,s.id FROM planning.workflow w
         JOIN planning.stage s ON w.id=s.workflow_id
         WHERE w.account_id=$1 AND w.status='running' AND s.status='running'",
    )
    .bind(app.account_id)
    .fetch_all(&app.db)
    .await?;
    for job in jobs {
        job.reconcile(
            &app,
            Status::Stopped,
            "The worker was interrupted. Review the saved inputs before retrying.",
        )
        .await?;
    }
    Ok(())
}

async fn invoke(kind: Kind, ctx: &Stage) -> anyhow::Result<Output> {
    match kind {
        Kind::Understand => airstrike_assessment::understand(ctx).await,
        Kind::Inspect => airstrike_assessment::inspect(ctx).await,
        Kind::Scope => airstrike_planner::scope(ctx).await,
        Kind::Describe => airstrike_design::describe(ctx).await,
        Kind::Implement => airstrike_author::implement(ctx).await,
        Kind::Maintain => airstrike_maintenance::maintain(ctx).await,
    }
}

/// A matching case number cannot establish that the setup, fixtures and
/// rules still match. Reuse the same Git checks as the run and review views.
fn writer_evidence(tree: crate::assets::Tree) -> Result<Value> {
    if tree.bindings_unavailable {
        return Err(Error::conflict(
            "Cannot verify existing test bindings. Restore the test history before retrying.",
        ));
    }
    Ok(json!({"valid_bindings":tree.bindings,"design_digests":tree.design_digests}))
}

impl Assignment {
    /// A later item can succeed after a failed turn. Keep a short account in
    /// the workflow even after progress and the final summary replace the title.
    fn observe(&mut self, event: &mut Event) {
        match event {
            Event::Progress {
                completed,
                total,
                message,
            } => {
                *message = redact(message);
                self.completed = *completed as i64;
                self.total = *total as i64;
                self.message = message.clone();
            }
            Event::Started { item, .. } => self.message = format!("Working on {}.", redact(item)),
            Event::Finished { item, .. } => self.message = format!("Checking {}.", redact(item)),
            Event::Recovered { item, .. } => {
                self.message = format!("Checking the saved reply for {}.", redact(item));
            }
            Event::Failed { item, reason } => {
                const LIMIT: usize = 12;
                fn short(value: &str, limit: usize) -> String {
                    if value.len() <= limit {
                        return value.into();
                    }
                    format!("{}…", &value[..value.floor_char_boundary(limit)])
                }
                *item = redact(item);
                *reason = redact(reason);
                self.message = format!(
                    "Agent error · {} · {}",
                    short(item, 160),
                    short(reason, 480)
                );
                if !self.gaps.contains(&self.message) {
                    match self.gaps.len() {
                        n if n < LIMIT => self.gaps.push(self.message.clone()),
                        LIMIT => self.gaps.push(
                            "Additional agent errors are recorded in the assignment history."
                                .into(),
                        ),
                        _ => {}
                    }
                }
            }
        }
    }

    fn summarize(&mut self, message: &str, gaps: &[String]) {
        self.message = redact(message);
        self.gaps.extend(gaps.iter().map(|gap| redact(gap)));
    }
}

impl Job {
    async fn lock(self, app: &App) -> Result<(Transaction<'static, Postgres>, Workflow)> {
        let mut tx = store::lock(app, self.project_id).await?;
        let flow = store::load(&mut tx, app.account_id, self.project_id, self.workflow_id).await?;
        Ok((tx, flow))
    }

    async fn run(self, app: App) -> Result<()> {
        let product = app.project(self.project_id).await?;
        let (mut tx, mut flow) = self.lock(&app).await?;
        let Some(item) = flow.running(self.id).cloned() else {
            return Ok(());
        };
        flow.authorize(&mut tx, &product.repo, item.stage == Kind::Maintain)
            .await?;
        tx.commit().await?;
        let evidence = match (item.stage, item.run_id) {
            (Kind::Implement, _) => writer_evidence(
                crate::assets::tree(&app, self.project_id, Some(&item.base)).await?,
            )?,
            (Kind::Maintain, Some(run)) => {
                let mut evidence =
                    crate::runs::maintenance_context(&app, self.project_id, run).await?;
                let tree = crate::assets::tree(&app, self.project_id, Some(&item.base)).await?;
                evidence["design_digests"] = json!(tree.design_digests);
                evidence
            }
            _ => Value::Null,
        };
        let scratch = app.scratch.clone();
        let repo = product.repo.clone();
        let input_item = item.clone();
        let snapshot = tokio::task::spawn_blocking(move || {
            input::prepare(&scratch, &repo, &flow, &input_item, evidence)
        })
        .await??;

        let (tx, mut events) = mpsc::unbounded_channel();
        let stage = Stage::new(
            item.stage.name(),
            snapshot.project,
            snapshot.source,
            snapshot.tests,
            redact(&item.instruction),
            snapshot.evidence,
            app.codex.clone(),
            item.allowance as usize,
            tx,
        );
        let stage = match checkpoints::open(&app, self.workflow_id, item.stage) {
            Some(dir) => stage.with_checkpoints(dir),
            None => stage,
        };
        app.workflows.0.lock().await.insert(self.id, stage.clone());
        // A user can stop the assignment while a large snapshot is still being copied.
        let (mut tx, mut current) = self.lock(&app).await?;
        if current.running(self.id).is_none() {
            return Ok(());
        }
        current
            .authorize(&mut tx, &product.repo, item.stage == Kind::Maintain)
            .await?;
        store::event(&mut tx,self.id,"snapshot",json!({
            "source_revision":stage.project.source_revision,"test_revision":stage.project.test_revision,
            "run_id":item.run_id,
            "generation":stage.evidence["current"]["generation"],
            "comparison_run_id":stage.evidence["comparison"]["id"],
            "comparison_generation":stage.evidence["comparison"]["generation"],
        })).await?;
        tx.commit().await?;

        let work = invoke(item.stage, &stage);
        tokio::pin!(work);
        let result = loop {
            tokio::select! {
                Some(event) = events.recv() => self.progress(&app,&stage,event).await?,
                result=&mut work => break result,
            }
        };
        while let Ok(event) = events.try_recv() {
            self.progress(&app, &stage, event).await?;
        }
        drop(snapshot.directory);
        if stage.stopped() {
            return Ok(());
        }
        let mut result = result?;
        if stage.recovered() > 0 {
            result.message.push_str(&format!(
                " Reused {} completed agent replies from this workflow.",
                stage.recovered()
            ));
        }
        let proposal = Proposal::prepare(&item, result.files)?;
        // Store only a receipt and diagnostics. The Git repository owns the actual files.
        let (mut tx, mut flow) = self.lock(&app).await?;
        let Some(row) = flow.running(self.id) else {
            return Ok(());
        };
        row.pending_write = Some(proposal.receipt);
        row.summarize(&result.message, &result.gaps);
        let spent = stage.spent() as i32;
        let used = spent - row.spent;
        row.spent = spent;
        flow.turns += used;
        flow.save(&mut tx, Some(self.id)).await?;
        tx.commit().await?;
        self.publish(
            &app,
            product.repo,
            proposal.groups,
            &stage.project.source_revision,
        )
        .await
    }

    async fn progress(self, app: &App, stage: &Stage, mut event: Event) -> Result<()> {
        let (mut tx, mut flow) = self.lock(app).await?;
        let Some(row) = flow.running(self.id) else {
            stage.stop();
            return Ok(());
        };
        row.active_turns = stage.active_turns();
        let spent = stage.spent() as i32;
        let used = spent - row.spent;
        row.spent = spent;
        row.observe(&mut event);
        flow.turns += used;
        store::event(&mut tx, self.id, "progress", event).await?;
        flow.save(&mut tx, Some(self.id)).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn publish(
        self,
        app: &App,
        repo: Repo,
        groups: Vec<(String, Vec<airstrike_repo::Change>)>,
        source: &str,
    ) -> Result<()> {
        let profile = app.profile().await?;
        let (mut tx, mut flow) = self.lock(app).await?;
        let Some(item) = flow.running(self.id).cloned() else {
            return Ok(());
        };
        flow.authorize(&mut tx, &repo, item.stage == Kind::Maintain)
            .await?;
        if repo.source_head()?.unwrap_or_default() != source {
            return Err(Error::conflict(
                "The product revision changed during this assignment.",
            ));
        }
        let author = app.user.clone();
        let revision = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
            if groups.is_empty() {
                let head = repo.head()?;
                if repo
                    .diff_paths(&item.base, &head)?
                    .iter()
                    .any(|p| proposal::permits_input(item.stage, p))
                {
                    return Err(airstrike_repo::Conflict.into());
                }
                return Ok(head);
            }
            let protected = proposal::inputs(item.stage)
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
            repo.commit_groups_if(&item.base, &author, &groups, &protected)
        })
        .await??;
        let row = flow.running(self.id).expect("The assignment is locked");
        let stage = row.stage;
        row.revision = revision.clone();
        row.status = Status::Completed;
        row.pending_write = None;
        row.active_turns.clear();
        flow.head = revision;
        store::event(&mut tx, self.id, "saved", json!({"revision":flow.head})).await?;
        let ids = flow.dispatch(&mut tx, &profile, None).await?;
        tx.commit().await?;
        checkpoints::clear(app, self.workflow_id, stage);
        launch(app.clone(), &flow, ids);
        Ok(())
    }

    async fn reconcile(self, app: &App, status: Status, message: &str) -> Result<()> {
        let profile = app.profile().await?;
        let project = app.project(self.project_id).await;
        let (mut tx, mut flow) = self.lock(app).await?;
        let Some(row) = flow.running(self.id) else {
            return Ok(());
        };
        let revision = if row.pending_write.is_some() {
            let recovered =
                project.and_then(|p| proposal::recover(&p.repo, row).map_err(Error::from));
            let Ok(revision) = recovered else {
                // The receipt must survive. Keep other projects usable and recheck
                // the destination before any user-authorized retry.
                row.status = Status::Failed;
                row.active_turns.clear();
                row.message =
                    "Cannot verify the Git save. Restore the checkout and select Retry.".into();
                store::event(&mut tx, self.id, "save_unconfirmed", json!({})).await?;
                flow.save(&mut tx, Some(self.id)).await?;
                tx.commit().await?;
                return Ok(());
            };
            revision
        } else {
            None
        };
        let stage = row.stage;
        let keep = revision.is_none() && status == Status::Stopped;
        if let Some(saved) = revision {
            row.revision = saved.clone();
            row.finish(Status::Completed, "Verified the completed Git handoff.");
            flow.head = saved;
        } else {
            row.finish(status, message);
        }
        store::event(&mut tx,self.id,"interrupted",json!({
            "message":message,"status":flow.stages.iter().find(|s|s.id==self.id).map(|s|s.status)
        })).await?;
        let ids = flow.dispatch(&mut tx, &profile, None).await?;
        tx.commit().await?;
        if !keep {
            checkpoints::clear(app, self.workflow_id, stage);
        }
        launch(app.clone(), &flow, ids);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_sees_verified_bindings_without_review_authority() {
        let mut tree = crate::assets::Tree::default();
        tree.accepted.insert("read".into(), 1);
        tree.design_digests.insert("read".into(), "digest".into());
        let binding = json!({
            "case_id":"read","revision":1,"variant_id":"owner","profile_id":"api",
            "native_id":"test_read","check_ids":["title"]
        });
        tree.bindings
            .push(serde_json::from_value(binding.clone()).unwrap());
        assert_eq!(
            writer_evidence(tree).unwrap(),
            json!({"valid_bindings":[binding],"design_digests":{"read":"digest"}})
        );
        let missing = crate::assets::Tree {
            bindings_unavailable: true,
            ..Default::default()
        };
        assert!(writer_evidence(missing).is_err());
    }

    #[test]
    fn partial_turn_failure_survives_later_progress_and_completion() {
        let mut row = Assignment::new(Kind::Describe);
        let mut error = Event::Failed {
            item: "describe-read".into(),
            reason: "Model unavailable\nAuthorization: Bearer fake-private-credential".into(),
        };
        row.observe(&mut error);
        row.observe(&mut error);
        row.observe(&mut Event::Progress {
            completed: 2,
            total: 2,
            message: "Finished the write case.".into(),
        });
        row.summarize(
            "One case saved.",
            &["The read case needs a description.".into()],
        );
        row.status = Status::Completed;
        let visible = json!(row);
        assert_eq!(visible["message"], "One case saved.");
        assert_eq!(visible["gaps"].as_array().unwrap().len(), 2);
        assert!(row.gaps[0].contains("describe-read · Model unavailable"));
        assert_eq!(row.gaps[1], "The read case needs a description.");
        assert!(!visible.to_string().contains("fake-private"));
        assert!(!json!(error).to_string().contains("fake-private"));
    }

    #[test]
    fn large_failures_cannot_hide_the_final_stage_gaps() {
        let mut row = Assignment::new(Kind::Scope);
        for index in 0..30 {
            row.observe(&mut Event::Failed {
                item: format!("operation-{index}"),
                reason: "文".repeat(300),
            });
        }
        row.summarize("Done.", &["Missing contract.".into()]);
        assert_eq!(row.gaps.len(), 14);
        assert!(row.gaps[0].ends_with('…'));
        assert!(row.gaps[12].contains("Additional agent errors"));
        assert_eq!(row.gaps[13], "Missing contract.");
    }
}
