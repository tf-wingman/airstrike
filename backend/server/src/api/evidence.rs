//! Keep replay independent from worker execution, mutable settings and AI services.
use super::Result;
use crate::service::Service;
use airstrike_core::{evaluator, programs};
use airstrike_model::{Assessment, Me};
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/runs/{run}/replay", post(replay))
        .route("/targets/{target}/runs/{run}/report", get(report))
        .route(
            "/targets/{target}/runs/{run}/artifacts/{artifact}",
            get(artifact),
        )
}

async fn replay(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run)): Path<(Uuid, Uuid)>,
) -> Result<Json<Assessment>> {
    let stored = server.store.scope(me.id, id).run(run).await?;
    Ok(Json(
        server
            .compute(move || evaluator::replay(&stored).map_err(Error::Conflict))
            .await?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    format: Option<String>,
}

async fn report(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run)): Path<(Uuid, Uuid)>,
    Query(query): Query<Report>,
) -> Result<Response> {
    let format = query.format.unwrap_or_else(|| "text".into());
    let mime = match format.as_str() {
        "html" => "text/html; charset=utf-8",
        "json" => "application/json",
        "text" => "text/plain; charset=utf-8",
        _ => return Err(Error::Invalid("Choose text, html or json".into()).into()),
    };
    let record = server.store.scope(me.id, id).run(run).await?;
    let body = server
        .compute(move || programs::render(&record, &format).map_err(Error::Invalid))
        .await?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response())
}

async fn artifact(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run, file)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Response> {
    let scope = server.store.scope(me.id, id);
    let (artifact, body) = server.artifacts.get(&scope, run, file).await?;
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&artifact.media_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", artifact.name))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}
