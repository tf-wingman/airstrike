//! Incident review is a separate channel from the chat history and cannot
//! rewrite any observation in a terminal run.
use super::{
    Result,
    input::{Input, Key},
};
use crate::service::Service;
use airstrike_model::{Incident, IncidentAction, IncidentCommand, Me};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/incidents", get(list))
        .route("/targets/{target}/incidents/{incident}", post(apply))
}

async fn list(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Incident>>> {
    Ok(Json(server.store.scope(me.id, id).incidents().await?))
}

async fn apply(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, incident)): Path<(Uuid, Uuid)>,
    key: Key,
    Input(body): Input<IncidentAction>,
) -> Result<Json<Incident>> {
    let scope = server.store.scope(me.id, id);
    let command = key.command(&body)?;
    if let Some(receipt) = scope.lookup(&command).await? {
        return Ok(Json(receipt));
    }
    let resolves = body.command == IncidentCommand::Resolve;
    let updated = server
        .incidents
        .apply(scope.clone(), &me.name, incident, &command, body)
        .await?;
    if resolves {
        server.dispatcher.spawn(scope)
    }
    Ok(Json(updated))
}
