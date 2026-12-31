//! Campaign orchestration. This module owns run permissions, durable claims,
//! frozen inputs, lifecycle, identities and evidence storage. The executor
//! handles native test invocations and recovery of their work.

mod cargo_lock;
mod controls;
mod files;
mod freeze;
mod package;
mod queries;
mod reports;
mod selection;
mod starts;
mod worker;

use crate::App;
use axum::{
    Router,
    routing::{get, post},
};

pub(crate) use queries::{chat_context, maintenance_context};
pub(crate) use selection::{Selection, validate_selection};
pub(crate) use starts::start_scheduled;
pub(crate) use worker::{Registry, start};

pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/projects/{id}/runs",
            get(queries::list).post(starts::manual),
        )
        .route("/api/projects/{id}/runs/{rid}", get(files::detail))
        .route("/api/projects/{id}/runs/{rid}/review", get(queries::review))
        .route(
            "/api/projects/{id}/runs/{rid}/control",
            post(controls::control),
        )
        .route(
            "/api/projects/{id}/runs/{rid}/observe",
            post(controls::observation),
        )
        .route("/api/projects/{id}/runs/{rid}/file", get(files::latest))
        .route(
            "/api/projects/{id}/runs/{rid}/files/{*path}",
            get(files::exact),
        )
        .route(
            "/api/projects/{id}/case-results",
            get(queries::case_results),
        )
}

#[cfg(test)]
mod db_tests;
