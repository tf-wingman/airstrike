//! Review a frozen Judge response without dispatching work or changing results.
use super::{
    Result,
    input::{Input, Key},
};
use crate::service::Service;
use airstrike_core::evaluator;
use airstrike_model::{Calibration, JudgeReference, Me, ReferenceInput};
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::Deserialize;
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route(
            "/targets/{target}/runs/{run}/calibration",
            get(report).post(record),
        )
        .route(
            "/targets/{target}/runs/{run}/calibration/history",
            get(history),
        )
}

async fn report(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((target, run)): Path<(Uuid, Uuid)>,
) -> Result<Json<Calibration>> {
    let scope = server.store.scope(me.id, target);
    let frozen = scope.run(run).await?;
    let references = scope.judge_references(run).await?;
    Ok(Json(
        server
            .compute(move || evaluator::calibration(&frozen, references).map_err(Error::Conflict))
            .await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    key: String,
    trial_id: Uuid,
}

async fn history(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((target, run)): Path<(Uuid, Uuid)>,
    Query(input): Query<Selection>,
) -> Result<Json<Vec<JudgeReference>>> {
    let scope = server.store.scope(me.id, target);
    Ok(Json(
        scope.judge_history(run, &input.key, input.trial_id).await?,
    ))
}

async fn record(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((target, run)): Path<(Uuid, Uuid)>,
    key: Key,
    Input(mut input): Input<ReferenceInput>,
) -> Result<Json<JudgeReference>> {
    let scope = server.store.scope(me.id, target);
    let command = key.command(&input)?;
    if let Some(prior) = scope.lookup(&command).await? {
        return Ok(Json(prior));
    }
    let frozen = scope.run(run).await?;
    if !frozen.status.terminal() || frozen.assessment.digest != input.assessment_digest {
        return Err(Error::Conflict("Refresh the completed Run before reviewing".into()).into());
    }
    let input = server
        .compute(move || {
            evaluator::validate_reference(&frozen, &input).map_err(Error::Invalid)?;
            evaluator::replay(&frozen).map_err(Error::Conflict)?;
            input.reason = input.reason.trim().to_owned();
            Ok(input)
        })
        .await?;
    Ok(Json(
        scope.record_judge_reference(&command, run, &input).await?,
    ))
}
