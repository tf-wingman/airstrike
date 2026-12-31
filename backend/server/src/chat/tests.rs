//! Exercise the API with a completed proposal. The test never contacts Codex.

use super::request::Message;
use crate::{
    App,
    api_tests::{ok, send},
    routes,
};
use axum::http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn control_is_scoped_to_one_project_request_and_revision(db: sqlx::PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("application");
    std::fs::create_dir(&root).unwrap();
    let state = App::fixture(&root, db).await.unwrap();
    let app = routes().with_state(state.clone());
    let settings = |name: &str| {
        json!({
            "name":name,"source":"","tests":dir.path().join(name),
            "inputs":[{"kind":"documentation","location":"Document policy","description":"Rename records"}],
            "include":[],"exclude":[],"inspect_tests":false,"targets":["local"],"notes":"",
            "budget":{"max_cases":20,"max_agent_turns":10,"parallel":1,"runner_secs":60,"timeout_secs":90,"max_bytes":4096}
        })
    };
    let project = ok(&app, "POST", "/api/projects", settings("First")).await;
    let second = ok(&app, "POST", "/api/projects", settings("Second")).await;
    let id: Uuid = serde_json::from_value(project["id"].clone()).unwrap();
    let prefix = format!("/api/projects/{id}");
    let suite = ok(
        &app,
        "POST",
        &format!("{prefix}/assets"),
        json!({
            "path":"suites/docs.json","base":project["head"],"reason":"Describe access",
            "value":{"id":"docs","schema_version":1,"revision":1,"title":"Documents",
                "purpose":"Rename","boundary":"API","setup":"Create records","case_ids":[]}
        }),
    )
    .await;
    let revision = &suite["revision"];
    let request_id = Uuid::new_v4();
    let mut body = json!({"id":request_id,"page":"suites","message":"Rename this suite to Access.",
        "context":{"suite":"docs","revision":revision}});
    let message: Message = serde_json::from_value(body.clone()).unwrap();
    let changes = json!([{"field":"/title","before":"Documents","after":"Access"}]);
    let proposal = json!({"target":"suite","id":"docs","confirm":true,
        "changes":[{"field":"/title","action":"set","value_json":"\"Access\""}]});
    sqlx::query(
        "INSERT INTO coordinator.turn (
        project_id,account_id,request_id,request_digest,context,message,base_revision,page,
        status,path,changes,proposal)
        VALUES ($1,$2,$3,$4,$5,$6,$7,'suites','confirmation','suites/docs.json',$8,$9)",
    )
    .bind(id)
    .bind(state.account_id)
    .bind(request_id)
    .bind(message.digest().unwrap())
    .bind(&body["context"])
    .bind(&message.message)
    .bind(&message.context.revision)
    .bind(changes)
    .bind(proposal)
    .execute(&state.db)
    .await
    .unwrap();
    let chat = format!("{prefix}/chat");
    let path = format!("{chat}/{request_id}/control");
    let pending = ok(&app, "POST", &chat, body.clone()).await;
    assert_eq!(pending["id"], body["id"]);
    assert!(pending.get("proposal").is_none() && pending.get("request_digest").is_none());
    body["message"] = json!("Another request");
    assert_eq!(
        send(&app, "POST", &chat, body).await.0,
        StatusCode::CONFLICT
    );

    let command =
        |action: &str, dirty: bool| json!({"action":action,"revision":revision,"dirty":dirty});
    let foreign = format!(
        "/api/projects/{}/chat/{request_id}/control",
        second["id"].as_str().unwrap()
    );
    assert_eq!(
        send(&app, "POST", &foreign, command("confirm", false))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, "POST", &path, command("apply", false)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(&app, "POST", &path, command("confirm", true)).await.0,
        StatusCode::CONFLICT
    );
    let (first, retry) = tokio::join!(
        ok(&app, "POST", &path, command("confirm", false)),
        ok(&app, "POST", &path, command("confirm", false))
    );
    assert_eq!(first, retry);
    assert_eq!(first["status"], "applied");
    let tree = ok(&app, "GET", &format!("{prefix}/tree"), Value::Null).await;
    assert_eq!(tree["revision"], first["revision"]);
    assert_eq!(tree["suites"][0]["revision"], 2);
    assert_eq!(tree["suites"][0]["title"], "Access");
}
