//! Exercise the HTTP contract against a disposable PostgreSQL installation.
//! Only explicit test URLs opt in. All requests go through the actual router.

#![cfg(unix)]

use airstrike_server::{
    api::router,
    auth::Principal,
    config::{Config, initialize},
    service::Service,
};
use airstrike_storage::Store;
use anyhow::{Result, ensure};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header, request::Builder},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

#[path = "api/calibration.rs"]
mod calibration;
#[path = "api/chat.rs"]
mod chat;
#[path = "api/definitions.rs"]
mod definitions;
#[path = "api/evidence.rs"]
mod evidence;
#[path = "api/runs.rs"]
mod runs;
#[path = "api/targets.rs"]
mod targets;

const TARGETS: &str = "/api/v1/targets";

fn write(builder: Builder, actor: &str, key: Uuid) -> Builder {
    builder
        .header(header::AUTHORIZATION, actor)
        .header("Idempotency-Key", key.to_string())
}

struct App {
    router: Router,
    store: Store,
    owner_id: Uuid,
    owner: String,
    outsider: String,
    member: String,
    member_id: Uuid,
}

async fn with_app(test: impl AsyncFnOnce(&App) -> Result<()>) -> Result<()> {
    with_open_access(vec![], test).await
}

async fn with_open_access(
    open_access: Vec<String>,
    test: impl AsyncFnOnce(&App) -> Result<()>,
) -> Result<()> {
    let Ok(database) = std::env::var("AIRSTRIKE_TEST_DATABASE_URL") else {
        return Ok(());
    };
    Store::migrate(&std::env::var("AIRSTRIKE_TEST_MIGRATION_URL")?).await?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("operator/config.toml");
    let token = initialize(&path, &dir.path().join("state"), None)?;
    let mut config = Config::read(&path)?;
    config.principals[0].open_access = open_access;
    // Different tests may enroll their local workers concurrently.
    config.workers[0].profile.identity = Uuid::now_v7().to_string();
    let (principal, member) = Principal::issue("Project member".into(), false);
    let member_id = principal.id;
    config.principals.push(principal);
    let (other, outsider) = Principal::issue("Other administrator".into(), true);
    config.principals.push(other);
    let service = Service::connect(&config, &database).await?;
    let app = App {
        router: router(service.clone()),
        store: service.store.clone(),
        owner_id: config.principals[0].id,
        owner: format!("Bearer {}", std::fs::read_to_string(token)?.trim()),
        member: format!("Bearer {member}"),
        outsider: format!("Bearer {outsider}"),
        member_id,
    };
    let result = test(&app).await;
    service.shutdown().await;
    result
}

impl App {
    async fn json(&self, request: Builder, input: Value, expected: StatusCode) -> Result<Value> {
        let request = if input.is_null() {
            request.body(Body::empty())?
        } else {
            request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&input)?))?
        };
        let route = format!("{} {}", request.method(), request.uri());
        let response = self.router.clone().oneshot(request).await?;
        ensure!(
            response.status() == expected,
            "{route} returned {}, expected {expected}",
            response.status()
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/json",
            "{route}"
        );
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await?;
        let value: Value = serde_json::from_slice(&bytes)?;
        if !expected.is_success() {
            ensure!(
                value["code"].is_string() && value["message"].is_string(),
                "Missing API error details on {route}"
            );
        }
        Ok(value)
    }

    async fn get(&self, path: &str, actor: &str, expected: StatusCode) -> Result<Value> {
        self.json(
            Request::get(path).header(header::AUTHORIZATION, actor),
            Value::Null,
            expected,
        )
        .await
    }
}

#[tokio::test]
async fn health_is_public_but_identity_and_catalog_require_a_bearer_by_default() -> Result<()> {
    with_app(async |app| {
        let health = app
            .json(Request::get("/health"), Value::Null, StatusCode::OK)
            .await?;
        assert_eq!(health["status"], "ok");
        for route in ["/api/v1/me", "/api/v1/catalog", "/api/v1/targets"] {
            app.json(
                Request::get(route).header(header::HOST, "localhost:8484"),
                Value::Null,
                StatusCode::UNAUTHORIZED,
            )
            .await?;
            app.get(route, "Bearer invalid", StatusCode::UNAUTHORIZED)
                .await?;
        }
        let member = app.get("/api/v1/me", &app.member, StatusCode::OK).await?;
        assert_eq!(member["id"], app.member_id.to_string());
        assert_eq!(member["admin"], false);
        assert_eq!(
            app.get("/api/v1/me", &app.owner, StatusCode::OK).await?["admin"],
            true
        );
        let catalog = app
            .get("/api/v1/catalog", &app.member, StatusCode::OK)
            .await?;
        assert!(
            catalog["roles"]
                .as_array()
                .is_some_and(|roles| !roles.is_empty())
        );
        assert_eq!(
            app.get("/api/v1/targets", &app.member, StatusCode::OK)
                .await?,
            json!([])
        );
        Ok(())
    })
    .await
}

#[tokio::test]
async fn open_access_keeps_existing_membership_and_write_receipts() -> Result<()> {
    let origin = "https://server.example:8484";
    with_open_access(vec![origin.into()], async |app| {
        let request = |builder: Builder| builder.header(header::HOST, "server.example:8484");
        let me = app
            .json(
                request(Request::get("/api/v1/me")),
                Value::Null,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(me["id"], app.owner_id.to_string());
        let input = json!({"name": "Shared project"});
        let key = Uuid::now_v7();
        let create = || request(Request::post(TARGETS)).header("Idempotency-Key", key.to_string());
        app.json(
            create().header(header::ORIGIN, "https://elsewhere.example"),
            input.clone(),
            StatusCode::UNAUTHORIZED,
        )
        .await?;
        let created = app
            .json(
                create().header(header::ORIGIN, origin),
                input.clone(),
                StatusCode::OK,
            )
            .await?;
        let replay = app
            .json(
                write(Request::post(TARGETS), &app.owner, key),
                input,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(created, replay);
        app.json(
            write(Request::post(TARGETS), &app.outsider, Uuid::now_v7()),
            json!({"name":"Private project"}),
            StatusCode::OK,
        )
        .await?;
        let targets = app
            .json(request(Request::get(TARGETS)), Value::Null, StatusCode::OK)
            .await?;
        assert_eq!(targets, json!([created]));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn malformed_paths_and_queries_return_safe_json_errors() -> Result<()> {
    with_app(async |app| {
        let target = app.target("Validation").await?;
        for path in [
            format!("{TARGETS}/not-a-uuid"),
            format!("{target}/events?limit=invalid-number"),
            format!("{target}/events?unexpected=value"),
        ] {
            let error = app.get(&path, &app.owner, StatusCode::BAD_REQUEST).await?;
            for supplied in ["not-a-uuid", "invalid-number", "unexpected=value"] {
                assert!(!error.to_string().contains(supplied));
            }
        }
        let request = Request::post("/api/v1/me")
            .header(header::AUTHORIZATION, &app.owner)
            .body(Body::empty())?;
        let response = app.router.clone().oneshot(request).await?;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let allowed = response.headers()[header::ALLOW].to_str()?;
        assert!(allowed.split(',').any(|s| s.trim() == "GET"));
        let body = to_bytes(response.into_body(), 4_096).await?;
        let error: Value = serde_json::from_slice(&body)?;
        assert!(error["code"].is_string() && error["message"].is_string());
        Ok(())
    })
    .await
}
