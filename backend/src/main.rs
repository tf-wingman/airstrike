mod assistant;
mod catalog;
mod executor;
mod program;
mod runs;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use catalog::Catalog;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::HashSet, env, net::Ipv4Addr, sync::Arc};
use tokio::{
    net::TcpListener,
    sync::{Mutex, Semaphore},
};
use tower_http::services::ServeDir;

struct Server {
    db: PgPool,
    catalog: Catalog,
    // Serialize changes to scope and planning, never the tests themselves.
    planning: Mutex<()>,
    conversations: Semaphore,
    drafts: Mutex<std::collections::VecDeque<(uuid::Uuid, catalog::Case)>>,
}
type App = Arc<Server>;

struct Error(StatusCode, &'static str);
type Result<T> = std::result::Result<T, Error>;

fn invalid(message: &'static str) -> Error {
    Error(StatusCode::BAD_REQUEST, message)
}
impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        eprintln!("Database operation failed: {error}");
        Error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not access the testing database.",
        )
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let directory = env::var_os("AIRSTRIKE_TARGET").unwrap_or_else(|| "targets/lurker".into());
    let catalog = Catalog::load(std::fs::canonicalize(directory)?)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 8484)).await?;
    let lan = if let Ok(value) = env::var("AIRSTRIKE_LAN_IP") {
        let ip: Ipv4Addr = value.parse()?;
        anyhow::ensure!(
            ip.is_private(),
            "AIRSTRIKE_LAN_IP must be a private IPv4 address"
        );
        Some(TcpListener::bind((ip, 8484)).await?)
    } else {
        None
    };
    let options = PgConnectOptions::new()
        .host("localhost")
        .username("dbo")
        .database("airstrike");
    let db = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    sqlx::migrate!("backend/db/migrations").run(&db).await?;
    runs::recover(&db).await?;
    let app = Arc::new(Server {
        db,
        catalog,
        planning: Mutex::new(()),
        conversations: Semaphore::new(1),
        drafts: Default::default(),
    });
    let router = Router::new()
        .route("/api/workspace", get(workspace))
        .route("/api/settings", post(settings))
        .route("/api/runs", post(runs::launch))
        .route("/api/runs/{id}", get(runs::detail))
        .route("/api/reviews", post(runs::review))
        .route("/api/drafts/{id}/approve", post(program::approve))
        .route("/api/chat", post(chat))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(app)
        .fallback_service(ServeDir::new("frontend/dist"));
    if let Some(lan) = lan {
        tokio::try_join!(serve(listener, router.clone()), serve(lan, router))?;
    } else {
        serve(listener, router).await?;
    }
    Ok(())
}

async fn serve(listener: TcpListener, router: Router) -> std::io::Result<()> {
    let addr = listener.local_addr()?;
    let mut hosts = vec![addr.to_string()];
    if addr.ip().is_loopback() {
        hosts.push(format!("localhost:{}", addr.port()));
    }
    let router = router.layer(middleware::from_fn_with_state(hosts, same_origin));
    println!("AirStrike listening on http://{addr}");
    axum::serve(listener, router).await
}

async fn same_origin(State(hosts): State<Vec<String>>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !hosts.iter().any(|allowed| allowed == host)
        || headers
            .get(header::ORIGIN)
            .is_some_and(|v| v != format!("http://{host}").as_str())
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'"
            .parse()
            .unwrap(),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

async fn workspace(State(app): State<App>) -> Result<Json<Value>> {
    let mut data = json!(app.catalog.inventory(&app.db).await?);
    data["runs"] = json!(runs::list(&app).await?);
    Ok(Json(data))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    kind: String,
    keys: Vec<String>,
    enabled: bool,
}
async fn settings(State(app): State<App>, Json(input): Json<Settings>) -> Result<StatusCode> {
    let _lock = app.planning.lock().await;
    let inventory = app.catalog.inventory(&app.db).await?;
    if input.keys.is_empty() || input.keys.len() > 100 {
        return Err(invalid("Choose between 1 and 100 items."));
    }
    let mut tx = app.db.begin().await?;
    for key in &input.keys {
        if input.kind == "resource" {
            let (host, resource) = key
                .split_once('/')
                .ok_or(invalid("Select a host resource."))?;
            if !inventory
                .hosts
                .iter()
                .any(|h| h.key == host && h.resources.iter().any(|r| r == resource))
            {
                return Err(invalid("Unknown host resource."));
            }
            sqlx::query("INSERT INTO testing.resource_setting (target_key,host_key,resource_key,enabled)
                VALUES ($1,$2,$3,$4) ON CONFLICT (target_key,host_key,resource_key) DO UPDATE SET enabled=EXCLUDED.enabled,updated_at=now()")
                .bind(&inventory.key).bind(host).bind(resource).bind(input.enabled).execute(&mut *tx).await?;
            continue;
        }
        let query = match input.kind.as_str() {
            "method" if inventory.methods.iter().any(|m| m.key == key) =>
                "INSERT INTO testing.method_setting (target_key, method_key, enabled) VALUES ($1,$2,$3)
                 ON CONFLICT (target_key,method_key) DO UPDATE SET enabled = EXCLUDED.enabled, updated_at = now()",
            "case" if inventory.cases.iter().any(|c| c.key == *key) =>
                "INSERT INTO testing.case_setting (target_key, case_key, active) VALUES ($1,$2,$3)
                 ON CONFLICT (target_key,case_key) DO UPDATE SET active = EXCLUDED.active, updated_at = now()",
            _ => return Err(invalid("Unknown inventory item.")),
        };
        sqlx::query(query)
            .bind(&inventory.key)
            .bind(key)
            .bind(input.enabled)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Chat {
    question: String,
    result: Option<uuid::Uuid>,
    #[serde(default)]
    messages: Vec<String>,
}
async fn chat(State(app): State<App>, Json(input): Json<Chat>) -> Result<Json<Value>> {
    let _permit = app.conversations.try_acquire().map_err(|_| {
        Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Another conversation is in progress.",
        )
    })?;
    if input.question.trim().is_empty() || input.question.len() > 4096 || input.messages.len() > 8 {
        return Err(invalid("Send a shorter question."));
    }
    let inventory = app.catalog.inventory(&app.db).await?;
    let cases: Vec<_> = inventory
        .cases
        .iter()
        .map(|c| {
            json!({
                "key":c.key,"name":c.name,"method":c.method,"category":c.category,
                "expected":c.expected,"active":c.active,"hosts":c.hosts,"resources":c.resources,"program":c.program,
            })
        })
        .collect();
    let hosts: Vec<_> = inventory
        .hosts
        .iter()
        .map(|h| json!({"key":h.key,"name":h.name,"resources":h.resources,"disabled":h.disabled}))
        .collect();
    let mut recent = runs::list(&app).await?;
    recent.truncate(3);
    for run in &mut recent {
        run.as_object_mut().unwrap().remove("id");
    }
    let evidence = match input.result {
        Some(id) => runs::evidence(&app, id).await?,
        None => Value::Null,
    };
    let context = json!({"tools":inventory.tools,"resources":inventory.resources,"selectedEvidence":evidence,"target":inventory.name,"methods":inventory.methods,"cases":cases,
        "hosts":hosts,"recentRuns":recent,"messages":input.messages});
    let mut answer = assistant::ask(context, input.question.trim())
        .await
        .map_err(|err| {
            eprintln!("Assistant: {err}");
            Error(
                StatusCode::BAD_GATEWAY,
                "Codex could not answer. Check the local Codex sign-in and try again.",
            )
        })?;
    answer.action = answer.action.filter(|action| {
        !action.keys.is_empty()
            && action.keys.iter().collect::<HashSet<_>>().len() == action.keys.len()
            && action.keys.iter().all(|key| match action.kind.as_str() {
                "run" => inventory
                    .cases
                    .iter()
                    .any(|c| c.key == *key && inventory.runnable(c)),
                "add" => inventory.cases.iter().any(|c| c.key == *key && !c.active),
                "enable" => inventory.methods.iter().any(|m| m.key == key && !m.enabled),
                _ => false,
            })
    });
    if let Some(program) = answer.proposal.take() {
        let old = inventory
            .cases
            .iter()
            .find(|c| c.key == program.edit && c.program.is_some() && c.active);
        let (key, version) = if program.edit.is_empty() {
            (format!("case-{}", uuid::Uuid::new_v4()), 1)
        } else if let Some(c) = old {
            (c.key.clone(), c.version + 1)
        } else {
            return Err(invalid(
                "Only active assistant cases can be revised. Create a separate case instead.",
            ));
        };
        let preview = program.compile(&inventory, key, version).map_err(invalid)?;
        program::validate_revision(&inventory, &preview).map_err(invalid)?;
        let token = uuid::Uuid::new_v4();
        let mut drafts = app.drafts.lock().await;
        drafts.push_front((token, preview.clone()));
        drafts.truncate(32);
        return Ok(Json(
            json!({"message":answer.message,"action":{"kind":"draft","keys":[],"token":token,"preview":preview}}),
        ));
    }
    Ok(Json(json!(answer)))
}
