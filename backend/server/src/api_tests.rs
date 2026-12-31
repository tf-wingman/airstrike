//! Opt in with a local SQLx test admin database. SQLx creates a disposable database.
use super::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

pub(crate) async fn send(
    app: &Router,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(path)
        .method(method)
        .header("content-type", "application/json")
        .header("x-airstrike", "1")
        .header("host", "127.0.0.1:8711")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or_else(|_| panic!("unexpected HTTP {status}")),
    )
}

pub(crate) async fn ok(app: &Router, method: &str, path: &str, body: Value) -> Value {
    let (status, body) = send(app, method, path, body).await;
    assert!(status.is_success(), "{path} {status} {body}");
    body
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn registration_review_and_edit(db: sqlx::PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("application");
    std::fs::create_dir(&root).unwrap();
    let state = App::fixture(&root, db).await.unwrap();
    let app = routes().with_state(state.clone());
    let first = ok(&app, "GET", "/api/profile", Value::Null).await;
    assert_eq!(first["workflow"]["implement"], true);
    assert_eq!(first["workflow"]["maintain"], false);
    let second = ok(
        &app,
        "PATCH",
        "/api/profile",
        json!({"workflow":{"implement":false}}),
    )
    .await;
    assert_eq!(second["workflow"]["implement"], false);
    assert_eq!(second["workflow"]["understand"], true);

    let mut settings = json!({"name":"Reader","source":"","tests":dir.path().join("assets"),
        "inputs":[{"kind":"service","location":"https://example.invalid","description":"Reads documents"}],
        "include":[],"exclude":[],"inspect_tests":false,"notes":"","targets":["local"],
        "budget":{"max_cases":50,"max_agent_turns":15,"parallel":2,"runner_secs":60,"timeout_secs":80,"max_bytes":4096}});
    let product = ok(&app, "POST", "/api/projects", settings.clone()).await;
    let id = product["id"].as_str().unwrap();
    let prefix = format!("/api/projects/{id}");
    settings["name"] = json!("Another");
    settings["tests"] = json!(dir.path().join("assets/nested"));
    assert_eq!(
        send(&app, "POST", "/api/projects", settings).await.0,
        StatusCode::CONFLICT
    );
    let asset_path = format!("{prefix}/assets");
    let suite=ok(&app,"POST",&asset_path,json!({"path":"suites/documents.json","base":product["head"],
        "reason":"Group by operation","value":{"id":"documents","schema_version":1,"revision":1,"title":"Documents",
        "purpose":"Edit a file","boundary":"Service","setup":"Prepare one document","case_ids":[]}})).await;
    let mut case: Value =
        serde_json::from_str(include_str!("../../cases/src/rename.json")).unwrap();
    case["revision"] = json!(1);
    let saved=ok(&app,"POST",&asset_path,json!({"path":"cases/rename.json","base":suite["revision"],"reason":"Cover viewer refusal","value":case})).await;
    let input = json!({"base":saved["revision"],"case_id":"rename","revision":1,"reason":"Reviewed the fresh read"});
    let acceptance = format!("{prefix}/acceptance");
    let receipt = ok(&app, "POST", &acceptance, input.clone()).await;
    assert_eq!(ok(&app, "POST", &acceptance, input).await, receipt);
    let tree = format!("{prefix}/tree");
    let accepted = ok(&app, "GET", &tree, Value::Null).await;
    assert_eq!(accepted["accepted"]["rename"], 1);
    let runs = format!("{prefix}/runs");
    let stale = json!({"base":saved["revision"],"expected_source_revision":"outdated",
        "purpose":"pr","targets":["local"],"selected":[{"case_id":"rename",
        "variant_id":case["variants"][0]["id"]}]});
    assert_eq!(
        send(&app, "POST", &runs, stale).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(ok(&app, "GET", &runs, Value::Null).await, json!([]));
    case["title"] = json!("Rename as viewer and editor");
    let mut edit = json!({"path":"cases/rename.json","base":saved["revision"],"reason":"Make both roles clear","value":case});
    let updated = ok(&app, "POST", &asset_path, edit.clone()).await;
    assert_eq!(updated["value"]["revision"], 2);
    assert_eq!(ok(&app, "POST", &asset_path, edit.clone()).await, updated);
    edit["value"]["title"] = json!("A conflicting rename");
    assert_eq!(
        send(&app, "POST", &asset_path, edit).await.0,
        StatusCode::CONFLICT
    );
    assert!(ok(&app, "GET", &tree, Value::Null).await["accepted"]["rename"].is_null());
    let old = format!("{}?revision={}", tree, saved["revision"].as_str().unwrap());
    assert_eq!(
        ok(&app, "GET", &old, Value::Null).await["accepted"]["rename"],
        1
    );
    let mut other = state;
    other.account_id = uuid::Uuid::now_v7();
    assert_eq!(
        send(&routes().with_state(other), "GET", &tree, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}
