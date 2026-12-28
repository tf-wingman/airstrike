//! Interactive requests are the only channel to Agent conversations. A
//! completed run never causes an automatic message or provider request here.
use super::{
    Result,
    input::{Input, Key},
};
use crate::service::Service;
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/models", get(models))
        .route("/targets/{target}/messages", get(history).post(send))
        .route(
            "/targets/{target}/agents/{agent}/interrupt",
            post(interrupt),
        )
}

async fn models(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ProviderCatalog>>> {
    let scope = server.store.scope(me.id, id);
    let target = scope.authorize(Access::Viewer).await?;
    if target.archived {
        return Err(Error::Conflict("Restore this Target to discover models".into()).into());
    }
    let result = server.agents.models(id).await;
    scope.authorize(Access::Viewer).await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    agent: Option<String>,
}

async fn history(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Query(query): Query<Selection>,
) -> Result<Json<Vec<Message>>> {
    let scope = server.store.scope(me.id, id);
    Ok(Json(scope.messages(query.agent.as_deref()).await?))
}

async fn send(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(input): Input<SendMessage>,
) -> Result<Json<Message>> {
    let scope = server.store.scope(me.id, id);
    let command = key.command(&input)?;
    Ok(Json(
        server
            .agents
            .send(scope, &command, input, server.dispatcher.clone())
            .await?,
    ))
}

#[derive(Serialize, Deserialize)]
enum Interrupt {
    Requested,
    Forbidden,
    NotActive(String),
}

async fn interrupt(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, agent)): Path<(Uuid, String)>,
    key: Key,
) -> Result<StatusCode> {
    let scope = server.store.scope(me.id, id);
    let cmd = key.command(&agent)?;
    // Reserve before looking up the active turn. A delivery retry must never
    // interrupt a later conversation, including after a lost HTTP response.
    let outcome = if let Some(receipt) = scope.begin_effect(&cmd).await? {
        receipt
    } else {
        let response = match server.agents.interrupt(&scope, &agent).await {
            Ok(()) => Interrupt::Requested,
            Err(Error::Conflict(reason)) => Interrupt::NotActive(reason),
            Err(Error::Forbidden) => Interrupt::Forbidden,
            Err(other) => return Err(other.into()),
        };
        scope.finish_effect(&cmd, response).await?
    };
    match outcome {
        Interrupt::Requested => Ok(StatusCode::NO_CONTENT),
        Interrupt::Forbidden => Err(Error::Forbidden.into()),
        Interrupt::NotActive(reason) => Err(Error::Conflict(reason).into()),
    }
}
