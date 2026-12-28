//! Versioned JSON API for the browser, desktop and terminal clients.

use crate::service::Service;
use airstrike_model::{Catalog, Me};
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::json;
use tower_http::set_header::SetResponseHeaderLayer;

mod conversations;
mod definitions;
mod evidence;
mod hosts;
mod incidents;
mod input;
mod runs;
mod streams;
mod targets;

struct Failure(StatusCode, &'static str, String);
type Result<T> = std::result::Result<T, Failure>;

impl From<Error> for Failure {
    fn from(err: Error) -> Self {
        let (status, code) = match &err {
            Error::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Error::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Error::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            Error::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            Error::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        Self(status, code, err.to_string())
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"code":self.1, "message":self.2}))).into_response()
    }
}

async fn require_login(
    State(service): State<Service>,
    mut req: Request,
    next: Next,
) -> Result<Response> {
    let me = service.auth.identify(req.headers()).ok_or_else(|| {
        Failure(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "A valid AirStrike token is required".into(),
        )
    })?;
    req.extensions_mut().insert(me);
    Ok(next.run(req).await)
}

async fn health(State(service): State<Service>) -> Result<Json<serde_json::Value>> {
    service.store.ping().await.map_err(|_| {
        Failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Database unavailable".into(),
        )
    })?;
    Ok(Json(
        json!({"status":"ok","version":env!("CARGO_PKG_VERSION")}),
    ))
}

async fn current(Extension(me): Extension<Me>) -> Json<Me> {
    Json(me)
}
async fn catalog() -> Json<Catalog> {
    Json(airstrike_core::programs::catalog())
}

pub fn router(service: Service) -> Router {
    let protected = Router::new()
        .route("/me", get(current))
        .route("/catalog", get(catalog))
        .merge(targets::routes())
        .merge(incidents::routes())
        .merge(conversations::routes())
        .merge(evidence::routes())
        .merge(streams::routes())
        .merge(runs::routes())
        .merge(hosts::routes())
        .merge(definitions::routes())
        .fallback(|| async { Failure::from(Error::NotFound) })
        .layer(DefaultBodyLimit::max(6 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            service.clone(),
            require_login,
        ));
    Router::new()
        .route("/health", get(health))
        .nest("/api/v1", protected)
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .with_state(service)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn internal_details_stay_out_of_errors() {
        let error = Error::Internal(anyhow::anyhow!("private fixture body"));
        let response = Failure::from(error).into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"code":"internal","message":"Storage failure"})
        );
    }
}
