//! One in-process control channel per active run. Durable state and action
//! claims live in PostgreSQL. The executor checkpoint owns attempt recovery.

use super::{Selection, freeze::Frozen, queries, reports};
use crate::{App, Error, Project, Result};
use airstrike_executor::{Control, Progress, Start, Workspace, execute, read_checkpoint};
use sqlx::types::Json;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Notify, mpsc, watch};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct Registry(Arc<Mutex<Workers>>);

#[derive(Default)]
struct Workers {
    active: HashMap<Uuid, watch::Sender<Control>>,
    closing: Option<Arc<Notify>>,
}

impl App {
    /// Called after the HTTP listener closes. Keep the runtime alive briefly
    /// for active invocations to save receipts. A long or lost command still
    /// follows the normal interrupted-worker recovery path.
    pub async fn drain_runs(&self) {
        let mut workers = self.runs.0.lock().await;
        let idle = Arc::new(Notify::new());
        workers.closing = Some(idle.clone());
        if workers.active.is_empty() {
            return;
        }
        for sender in workers.active.values() {
            sender.send_modify(|control| {
                if *control != Control::Stop {
                    *control = Control::Suspend;
                }
            });
        }
        drop(workers);
        // A closed control channel only means execution has ended. The
        // worker must still save the last progress update or final report.
        let _ = tokio::time::timeout(Duration::from_secs(5), idle.notified()).await;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Job {
    pub id: Uuid,
    pub project: Uuid,
    pub generation: i32,
}

/// Never start a test as a side effect of server startup. A user can recover
/// the saved checkpoint, including uncertain attempts and outstanding cleanup.
pub async fn start(app: App) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE execution.run SET status='interrupted', updated_at=now(),
                error='Server stopped before the campaign was saved. Recover the checkpoint.'
         WHERE account_id=$1 AND status IN ('queued','running','paused','stopping')",
    )
    .bind(app.account_id)
    .execute(&app.db)
    .await?;
    Ok(())
}

impl Job {
    pub(super) async fn inputs(self, app: &App) -> Result<(Project, Arc<Frozen>, Selection)> {
        let (Json(frozen), Json(selection)) = sqlx::query_as::<_, (Json<Frozen>, Json<Selection>)>(
            "SELECT frozen,selection FROM execution.run
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4",
        )
        .bind(app.account_id)
        .bind(self.project)
        .bind(self.id)
        .bind(self.generation)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(changed)?;
        Ok((
            app.project(self.project).await?,
            Arc::new(frozen),
            selection,
        ))
    }

    /// Retry, recovery and a manual observation compete for the same revision.
    pub(super) async fn claim(self, app: &App, previous: &str) -> Result<()> {
        let result = sqlx::query(
            "UPDATE execution.run SET status='queued',error='',progress=NULL,updated_at=now()
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4 AND status=$5",
        )
        .bind(app.account_id)
        .bind(self.project)
        .bind(self.id)
        .bind(self.generation)
        .bind(previous)
        .execute(&app.db)
        .await?;
        if result.rows_affected() != 1 {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) async fn release(self, app: &App, status: &str, message: &str) {
        let message = airstrike_discovery::redact(message);
        let message: String = message.chars().filter(|&c| c != '\0').take(1024).collect();
        if sqlx::query(
            "UPDATE execution.run SET status=$5,error=$6,updated_at=now()
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4
               AND status IN ('queued','running','paused','stopping')",
        )
        .bind(app.account_id)
        .bind(self.project)
        .bind(self.id)
        .bind(self.generation)
        .bind(status)
        .bind(message)
        .execute(&app.db)
        .await
        .is_err()
        {
            tracing::error!(run=%self.id,"Unable to record run status. Preserve the executor checkpoint.");
        }
    }

    /// Serialize the command and its database transition. A stale UI cannot
    /// stop a subsequent retry, even if it still references the same run ID.
    pub(super) async fn steer(self, app: &App, control: Control) -> Result<()> {
        let workers = app.runs.0.lock().await;
        let sender = workers.active.get(&self.id).ok_or_else(changed)?;
        if sender.is_closed() || workers.closing.is_some() {
            return Err(changed());
        }
        let (status, allowed) = match control {
            Control::Pause => ("paused", vec!["running"]),
            Control::Run => ("running", vec!["paused"]),
            Control::Stop => ("stopping", vec!["queued", "running", "paused"]),
            Control::Suspend => return Err(changed()),
        };
        let result = sqlx::query(
            "UPDATE execution.run SET status=$5,updated_at=now(),
                    stop_requested_at=CASE WHEN $5='stopping' THEN now() ELSE stop_requested_at END
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4 AND status=ANY($6)",
        )
        .bind(app.account_id)
        .bind(self.project)
        .bind(self.id)
        .bind(self.generation)
        .bind(status)
        .bind(allowed)
        .execute(&app.db)
        .await?;
        if result.rows_affected() != 1 {
            return Err(changed());
        }
        sender.send(control).map_err(|_| changed())
    }

    /// The HTTP request may finish before the worker. Keep its owner and
    /// progress sink alive until the executor releases all assignments.
    pub(super) fn launch(self, app: App, start: Start, prior_parser: Option<String>) {
        tokio::spawn(async move {
            let (tx, rx) = watch::channel(Control::Run);
            {
                let mut workers = app.runs.0.lock().await;
                if workers.closing.is_some() {
                    tx.send_replace(Control::Suspend);
                } else {
                    workers.active.insert(self.id, tx.clone());
                }
            }
            let worker = app.clone();
            let result =
                tokio::spawn(async move { self.run(&worker, start, rx, prior_parser).await }).await;
            let error = match result {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(_) => Some("The executor stopped before the result was saved.".into()),
            };
            if let Some(error) = error {
                self.release(&app, "failed", &error).await;
            }
            let mut workers = app.runs.0.lock().await;
            if workers
                .active
                .get(&self.id)
                .is_some_and(|sender| sender.same_channel(&tx))
            {
                workers.active.remove(&self.id);
            }
            if workers.active.is_empty()
                && let Some(idle) = &workers.closing
            {
                idle.notify_one();
            }
        });
    }

    async fn run(
        self,
        app: &App,
        start: Start,
        control: watch::Receiver<Control>,
        prior_parser: Option<String>,
    ) -> Result<()> {
        let (project, frozen, selection) = self.inputs(app).await?;
        // Reparse never rewrites the checkpoint. Only a retry has checked
        // that this interpretation matches the original attempts.
        let parser_revision = prior_parser
            .filter(|p| start != Start::Recover || p != airstrike_executor::PARSER_REVISION)
            .or_else(|| frozen.parser_revision.clone())
            .unwrap_or_else(|| "unknown".into());
        if start == Start::Recover {
            // A completed checkpoint needs only rendering. No current package,
            // target or runner is needed to restore a missing report.
            let campaign = frozen.clone();
            let repo = project.repo.clone();
            let saved = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let workspace = Workspace::new(
                    Default::default(),
                    None,
                    repo.output_dir(&self.id.to_string())?,
                );
                read_checkpoint(&campaign.campaign, &workspace)
            })
            .await?
            .map_err(|_| {
                Error::conflict(
                    "The original checkpoint is missing or invalid. No work was repeated.",
                )
            })?;
            if matches!(
                saved.state.as_str(),
                "completed" | "stopped" | "interrupted"
            ) {
                // A manual save can be interrupted between the durable
                // checkpoint and the report transaction.
                if self.generation > 1 {
                    let prior = queries::lookup(app, self.project, self.id).await?;
                    if let Some(result) = prior.result
                        && reports::added_observations(&result, &saved)
                    {
                        return reports::save(
                            app,
                            &project,
                            self,
                            frozen,
                            saved,
                            prior.parser_revision,
                            Some(result.0),
                        )
                        .await;
                    }
                }
                return reports::save(app, &project, self, frozen, saved, parser_revision, None)
                    .await;
            }
        }
        frozen.authorize(app, &project, &selection)?;
        let package = app.package(&project);
        let inputs = frozen.clone();
        let scratch = app.scratch.clone();
        let repo = project.repo.clone();
        let (guard, workspace) = tokio::task::spawn_blocking(move || {
            inputs.workspace(&repo, &scratch, package.as_deref())
        })
        .await??;
        // Check the permission boundary again after copying potentially large inputs.
        frozen.authorize(app, &app.project(self.project).await?, &selection)?;
        let stopping = sqlx::query_scalar::<_, bool>(
            "UPDATE execution.run SET status=CASE WHEN stop_requested_at IS NOT NULL
                    OR status='stopping' THEN 'stopping' ELSE 'running' END,
                    progress=NULL,error='',updated_at=now()
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4 AND status IN ('queued','stopping')
             RETURNING status='stopping'",
        )
        .bind(app.account_id)
        .bind(self.project)
        .bind(self.id)
        .bind(self.generation)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(changed)?;
        // A crash can separate the committed Stop from its in-memory signal.
        // Recover the evidence without dispatching any pending assignments.
        let control = if stopping {
            watch::channel(Control::Stop).1
        } else {
            control
        };
        let (progress, updates) = mpsc::unbounded_channel();
        let writer = tokio::spawn(self.progress(app.clone(), updates));
        let outcome = execute(frozen.campaign.clone(), workspace, start, control, progress).await;
        drop(guard);
        let _ = writer.await;
        let outcome = outcome?;
        if outcome.state == "paused" {
            self.release(
                app,
                "interrupted",
                "Server stopped. Recover the saved checkpoint.",
            )
            .await;
            return Ok(());
        }
        reports::save(app, &project, self, frozen, outcome, parser_revision, None).await
    }

    async fn progress(self, app: App, mut updates: mpsc::UnboundedReceiver<Progress>) {
        while let Some(mut progress) = updates.recv().await {
            // Coalesce display updates only. All events remain in the worker log.
            while let Ok(latest) = updates.try_recv() {
                progress = latest;
            }
            if sqlx::query(
                "UPDATE execution.run SET progress=$5,updated_at=now()
                 WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$4",
            )
            .bind(app.account_id)
            .bind(self.project)
            .bind(self.id)
            .bind(self.generation)
            .bind(Json(progress))
            .execute(&app.db)
            .await
            .is_err()
            {
                tracing::warn!(run=%self.id,"Cannot publish campaign progress");
            }
        }
    }
}

fn changed() -> Error {
    Error::conflict("The run changed. Reload before sending another command.")
}
