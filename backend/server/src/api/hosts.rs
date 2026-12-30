//! Only Target-enrolled Hosts may be probed. Operator addresses and
//! credentials are never taken from an HTTP request.
use super::{
    Result,
    input::{Input, Key},
};
use crate::service::Service;
use airstrike_model::*;
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use chrono::Utc;
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/bindings", get(bindings))
        .route("/targets/{target}/probe", post(probe))
}

async fn bindings(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Binding>>> {
    server
        .store
        .scope(me.id, id)
        .authorize(Access::Viewer)
        .await?;
    Ok(Json(server.registry.visible(id)))
}

async fn probe(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    key: Key,
    Input(body): Input<ProbeRequest>,
) -> Result<Json<ProbeResult>> {
    let scope = server.store.scope(me.id, id);
    let command = key.command(&body)?;
    if let Some(receipt) = scope.lookup(&command).await? {
        return Ok(Json(receipt));
    }
    let detail = scope.detail().await?;
    let host = detail
        .definition
        .hosts
        .iter()
        .find(|h| h.key == body.host)
        .ok_or(Error::NotFound)?;
    let worker = server.registry.worker(id, host)?;
    scope.check_bindings(&detail.definition).await?;
    if let Some(receipt) = scope.begin_effect(&command).await? {
        return Ok(Json(receipt));
    }
    let mut receipt = ProbeResult {
        host: host.key.clone(),
        ..Default::default()
    };
    match worker.probe().await {
        Ok(probe) => {
            receipt.platform = probe.os;
            receipt.architecture = probe.arch;
            receipt.available = (host.platform.is_empty() || host.platform == receipt.platform)
                && (host.architecture.is_empty() || host.architecture == receipt.architecture);
            receipt.message = if receipt.available {
                format!(
                    "Host verified with {} logical CPUs and {} command bindings",
                    probe.cpu_count,
                    probe.commands.len()
                )
            } else {
                "Host platform or architecture differs from the values saved in Resources.".into()
            };
        }
        Err(_) => {
            receipt.message =
                "Could not verify this Host. Check the operator profile and worker connection."
                    .into()
        }
    }
    receipt.observed_at = Utc::now();
    Ok(Json(scope.finish_effect(&command, receipt).await?))
}
