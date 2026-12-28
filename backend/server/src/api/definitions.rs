//! The preview, the deployed test and its prior revisions have separate identities.
use super::{
    Result,
    input::{Input, Key},
};
use crate::{preview_with_bindings, service::Service, validate_edit};
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/definition", put(save))
        .route("/targets/{target}/revisions", get(history))
        .route("/targets/{target}/revisions/{number}", get(revision))
        .route("/targets/{target}/preview", post(plan))
}

async fn history(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Revision>>> {
    Ok(Json(server.store.scope(me.id, id).revisions().await?))
}
async fn revision(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, number)): Path<(Uuid, i32)>,
) -> Result<Json<Definition>> {
    Ok(Json(
        server.store.scope(me.id, id).definition(number).await?,
    ))
}

async fn save(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<SaveDefinition>,
) -> Result<Json<TargetDetail>> {
    let scope = server.store.scope(me.id, id);
    let cmd = key.command(&body)?;
    if let Some(prior) = scope.lookup(&cmd).await? {
        return Ok(Json(prior));
    }
    if body.reason.trim().is_empty() || body.reason.len() > 4096 || body.reason.contains('\0') {
        return Err(
            Error::Invalid("Provide a reason for the revision, up to 4096 bytes".into()).into(),
        );
    }
    let current = scope.detail().await?;
    if current.target.revision != body.revision {
        return Err(Error::Conflict("Target changed. Reload before saving.".into()).into());
    }
    let registry = server.registry.clone();
    let body = server
        .compute(move || {
            validate_edit(current.target.access, &current.definition, &body.definition)?;
            if body.definition.hosts != current.definition.hosts {
                registry.check(id, &body.definition)?;
            }
            Ok(body)
        })
        .await?;
    Ok(Json(scope.save_definition(&cmd, &body).await?))
}

async fn plan(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Input(input): Input<LaunchScope>,
) -> Result<Json<Plan>> {
    let current = server.store.scope(me.id, id).detail().await?;
    let bindings = server.registry.visible(id);
    Ok(Json(
        server
            .compute(move || preview_with_bindings(&current, &input, &bindings))
            .await?,
    ))
}
