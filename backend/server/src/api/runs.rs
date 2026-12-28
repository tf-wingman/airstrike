//! Start, observe and control independent runs on a single Target.
use super::{
    Result,
    input::{Input, Key},
};
use crate::{prepare_run_with_bindings, service::Service};
use airstrike_core::execution;
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/runs", get(list).post(start))
        .route("/targets/{target}/runs/{run}", get(detail))
        .route("/targets/{target}/runs/{run}/control", post(control))
}

async fn list(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<RunSummary>>> {
    Ok(Json(server.store.scope(me.id, id).runs().await?))
}

async fn detail(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run)): Path<(Uuid, Uuid)>,
) -> Result<Json<Run>> {
    Ok(Json(server.store.scope(me.id, id).run(run).await?))
}

async fn start(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<StartRun>,
) -> Result<Json<Run>> {
    let scope = server.store.scope(me.id, id);
    let command = key.command(&body)?;
    if let Some(run) = scope.lookup(&command).await? {
        return Ok(Json(run));
    }
    let current = scope.detail().await?;
    server.registry.check(id, &current.definition)?;
    scope.check_bindings(&current.definition).await?;
    let bindings = server.registry.visible(id);
    let run = server
        .compute(move || {
            prepare_run_with_bindings(
                &current,
                &body.scope,
                Some(&body.digest),
                &me.name,
                &bindings,
            )
        })
        .await?;
    let accepted = scope.create_run(&command, run.plan.revision, &run).await?;
    server.dispatcher.spawn(scope);
    Ok(Json(accepted))
}

async fn control(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run)): Path<(Uuid, Uuid)>,
    key: Key,
    Input(body): Input<Control>,
) -> Result<Json<Run>> {
    let scope = server.store.scope(me.id, id);
    let command = key.command(&body)?;
    // A loss of worker credentials must never prevent a stop or abort.
    if !matches!(body.command, CommandKind::Stop | CommandKind::Abort) {
        if let Some(receipt) = scope.lookup(&command).await? {
            return Ok(Json(receipt));
        }
        let current = scope.detail().await?;
        server.registry.check(id, &current.definition)?;
        scope.check_bindings(&current.definition).await?;
    }
    let result = scope
        .update_run(run, Some(&command), move |record| {
            execution::control(record, &body, &me.name).map_err(Error::Conflict)
        })
        .await?;
    server.dispatcher.spawn(scope);
    Ok(Json(result))
}
