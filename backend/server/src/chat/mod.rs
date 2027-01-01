//! Coordinator chat. A model can only propose an edit. A separate, scoped
//! control request applies the exact proposal while the editor is still clean.

mod edits;
mod prompt;
mod request;
mod save;
mod worker;

use crate::{App, Error, Result, assets, runs};
use airstrike_codex::Control;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use request::Message;
use save::Decision;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};
use tokio::{
    sync::{Mutex, mpsc},
    task::spawn_blocking,
};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct Registry(Arc<Mutex<HashMap<Uuid, mpsc::Sender<Control>>>>);

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/projects/{id}/chat", get(history).post(send))
        .route("/api/projects/{id}/chat/{tid}", get(show))
        .route("/api/projects/{id}/chat/{tid}/control", post(control))
}

/// Codex history cannot authorize an edit after an interrupted Coordinator turn.
pub async fn start(app: App) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE coordinator.turn SET status='failed',updated_at=now(),
        reply='This request was interrupted. No proposal was saved.'
        WHERE account_id=$1 AND status='pending'",
    )
    .bind(app.account_id)
    .execute(&app.db)
    .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
struct Turn {
    #[serde(skip)]
    id: Uuid,
    #[serde(skip)]
    request_digest: Vec<u8>,
    #[serde(skip)]
    proposal: Option<Value>,
    #[serde(rename = "id")]
    request_id: Uuid,
    message: String,
    page: String,
    context: Value,
    created_at: DateTime<Utc>,
    status: String,
    reply: String,
    path: String,
    revision: String,
    changes: Value,
}

const SELECT: &str = "SELECT *,coalesce(saved_revision,base_revision) AS revision
    FROM coordinator.turn WHERE project_id=$1 AND account_id=$2";

async fn history(State(app): State<App>, Path(project): Path<Uuid>) -> Result<Json<Vec<Turn>>> {
    app.project(project).await?;
    let rows = sqlx::query_as(&format!("{SELECT} ORDER BY created_at,id"))
        .bind(project)
        .bind(app.account_id)
        .fetch_all(&app.db)
        .await?;
    Ok(Json(rows))
}

async fn load(app: &App, project: Uuid, id: Uuid) -> Result<Turn> {
    Ok(sqlx::query_as(&format!("{SELECT} AND request_id=$3"))
        .bind(project)
        .bind(app.account_id)
        .bind(id)
        .fetch_one(&app.db)
        .await?)
}

async fn show(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Turn>> {
    app.project(project).await?;
    Ok(Json(load(&app, project, id).await?))
}

async fn send(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Json(message): Json<Message>,
) -> Result<Json<Turn>> {
    // A dropped HTTP connection must not abandon a committed assignment.
    tokio::spawn(offer(app, project, message)).await?.map(Json)
}

async fn offer(app: App, project_id: Uuid, message: Message) -> Result<Turn> {
    let product = app.project(project_id).await?;
    let digest = message.digest()?;
    let selected_run = if let Some(run) = message.context.run {
        Some(runs::chat_context(&app, project_id, run, message.context.assignment()?).await?)
    } else {
        None
    };
    let base = if let Some(run) = &selected_run {
        message.context.run_revision(run)?
    } else if message.context.revision.is_empty() {
        let repo = product.repo.clone();
        spawn_blocking(move || repo.head()).await??
    } else {
        message.context.revision.clone()
    };
    let turn = sqlx::query_as::<_,Turn>(
        "INSERT INTO coordinator.turn
         (project_id,account_id,request_id,request_digest,page,context,message,base_revision,status,reply)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending','Preparing your selection.')
         ON CONFLICT (project_id,account_id,request_id) DO NOTHING
         RETURNING *,base_revision AS revision"
    ).bind(project_id).bind(app.account_id).bind(message.id).bind(&digest)
        .bind(&message.page).bind(serde_json::to_value(&message.context)?)
        .bind(&message.message).bind(&base).fetch_optional(&app.db).await?;
    let Some(turn) = turn else {
        let prior = load(&app, project_id, message.id).await?;
        if prior.request_digest != digest {
            return Err(Error::conflict(
                "This request ID was already used for a different message or selection.",
            ));
        }
        return Ok(prior);
    };

    let id = turn.id;
    let (sender, receiver) = mpsc::channel(1);
    app.chat.0.lock().await.insert(id, sender);
    tokio::spawn(async move {
        if let Err(error) =
            worker::run(&app, product, id, base, message, selected_run, receiver).await
        {
            let reply = worker::public_error(&error);
            if sqlx::query(
                "UPDATE coordinator.turn SET status='failed',reply=$2,updated_at=now()
                WHERE id=$1 AND status='pending'",
            )
            .bind(id)
            .bind(reply)
            .execute(&app.db)
            .await
            .is_err()
            {
                tracing::error!(%id,"Failed to record a Coordinator interruption");
            }
        }
        app.chat.0.lock().await.remove(&id);
    });
    Ok(turn)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    action: Decision,
    dirty: bool,
    revision: String,
}

async fn control(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Json(command): Json<Command>,
) -> Result<Json<Turn>> {
    tokio::spawn(decide(app, project, id, command))
        .await?
        .map(Json)
}

async fn decide(app: App, project: Uuid, id: Uuid, command: Command) -> Result<Turn> {
    let repo = app.project(project).await?.repo;
    let mut tx = app.db.begin().await?;
    let turn = sqlx::query_as::<_, Turn>(&format!("{SELECT} AND request_id=$3 FOR UPDATE"))
        .bind(project)
        .bind(app.account_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let key = turn.id;
    if !matches!(
        turn.status.as_str(),
        "pending" | "proposed" | "confirmation"
    ) {
        return Ok(turn);
    }
    if command.action != Decision::Cancel {
        if command.dirty || turn.revision != command.revision {
            return Err(Error::conflict(
                "Resolve unsaved edits and reload this proposal.",
            ));
        }
        if !matches!(
            (turn.status.as_str(), command.action),
            ("proposed", Decision::Apply) | ("confirmation", Decision::Confirm)
        ) {
            return Err(Error::conflict("This request needs a different decision."));
        }
    }

    let pending = turn.status == "pending";
    let resolution = if pending {
        Ok(None)
    } else {
        let user = app.user.clone();
        let proposal = serde_json::from_value(
            turn.proposal
                .ok_or_else(|| Error::conflict("Missing proposal."))?,
        )?;
        let context = serde_json::from_value(turn.context)?;
        spawn_blocking(move || {
            save::resolve(
                &repo,
                &user,
                key,
                &context,
                &proposal,
                &turn.changes,
                command.action,
            )
        })
        .await?
    };
    let (status, revision, reply) = match resolution {
        Ok(Some(revision)) => (
            "applied",
            Some(revision),
            "Review the changes below.".to_owned(),
        ),
        Ok(None) => ("cancelled", None, "No edit was applied.".to_owned()),
        Err(e) if e.is::<airstrike_repo::Conflict>() || e.is::<assets::Stale>() => (
            "conflict",
            None,
            "This record changed. Reload it before requesting another edit.".to_owned(),
        ),
        Err(e) => ("failed", None, worker::public_error(&e.into())),
    };
    let current = sqlx::query_as(
        "UPDATE coordinator.turn SET status=$2,saved_revision=$3,reply=$4,updated_at=now()
         WHERE id=$1 RETURNING *,coalesce(saved_revision,base_revision) AS revision",
    )
    .bind(key)
    .bind(status)
    .bind(revision)
    .bind(reply)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    if pending && let Some(sender) = app.chat.0.lock().await.remove(&key) {
        let _ = sender.try_send(Control::Interrupt);
    }
    Ok(current)
}

#[cfg(test)]
mod tests;
