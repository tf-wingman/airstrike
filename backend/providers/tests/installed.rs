//! Opt-in compatibility tests with installed binaries. The CLI sees a disposable
//! filesystem and a loopback network with a mock model. No real account is used.
#![cfg(target_os = "linux")]

use airstrike_providers::{Connection, Error, Turn};
use axum::{
    Json, Router,
    http::{StatusCode, Uri, header::CONTENT_TYPE},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tempfile::tempdir_in;
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    process::Command,
    sync::mpsc,
    time::{Duration, sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MODEL_SERVER: &str = "127.0.0.1:18473";
const OPENCODE_SERVER: &str = "127.0.0.1:18474";
const REPLY: &str = "Offline reply";

fn run_isolated(name: &str) -> bool {
    let executable = std::env::current_exe().unwrap();
    if executable == Path::new("/offline-provider-test") {
        return false;
    }
    let status = std::process::Command::new("bwrap")
        .args(["--unshare-all", "--die-with-parent", "--clearenv"])
        .args(["--tmpfs", "/state"])
        .args(["--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib"])
        .args([
            "--symlink",
            "usr/lib",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
        ])
        .args([
            "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--chdir", "/tmp",
        ])
        .args([
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp",
        ])
        .arg("--ro-bind")
        .arg(&executable)
        .arg("/offline-provider-test")
        .args([
            "--",
            "/offline-provider-test",
            "--exact",
            name,
            "--ignored",
            "--nocapture",
        ])
        .status()
        .expect("Install bubblewrap for isolated provider tests");
    assert!(status.success());
    true
}

fn responses_fixture() -> String {
    let answer = json!({
        "type":"message","role":"assistant","phase":"final_answer","id":"msg_test",
        "status":"completed","content":[{"type":"output_text","text":REPLY}]
    });
    let events = [
        json!({"type":"response.created","response":{"id":"resp_1","status":"in_progress"}}),
        json!({"type":"response.output_item.added","output_index":0,"item":{
            "type":"message","role":"assistant","id":"msg_test","phase":"final_answer",
            "status":"in_progress","content":[]
        }}),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,
               "item_id":"msg_test","delta":REPLY}),
        json!({"type":"response.output_item.done","output_index":0,"item":answer}),
        json!({"type":"response.completed","response":{"id":"resp_1","status":"completed","output":[answer]}}),
    ];
    events
        .iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
        })
        .collect()
}

fn completions_fixture() -> String {
    let chunk = |delta: Value, reason: Value| {
        let event = json!({"id":"chunk","object":"chat.completion.chunk","created":1,
            "model":"probe","choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
        format!("data: {event}\n\n")
    };
    chunk(json!({"role":"assistant","content":REPLY}), Value::Null)
        + &chunk(json!({}), json!("stop"))
        + "data: [DONE]\n\n"
}

async fn conversation(connection: Connection, model: &str) {
    let listener = TcpListener::bind(MODEL_SERVER).await.unwrap();
    let (tx, mut calls) = mpsc::unbounded_channel();
    let wait = Arc::new(AtomicBool::new(false));
    let hold = wait.clone();
    let handler = move |uri: Uri, Json(payload): Json<Value>| {
        let tx = tx.clone();
        let hold = hold.clone();
        async move {
            tx.send(payload).unwrap();
            if hold.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            let response = if uri.path() == "/v1/responses" {
                responses_fixture()
            } else {
                completions_fixture()
            };
            ([(CONTENT_TYPE, "text/event-stream")], response)
        }
    };
    let router = Router::new()
        .route(
            "/v1/responses",
            get(|| async { StatusCode::UPGRADE_REQUIRED }).post(handler.clone()),
        )
        .route("/v1/chat/completions", post(handler));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut request = Turn {
        target_id: Uuid::new_v4(),
        thread: None,
        model: model.into(),
        effort: Some("high".into()),
        instructions: "Reply in text".into(),
        prompt: "Fixture prompt".into(),
    };
    for _ in 0..2 {
        let reply = timeout(
            Duration::from_secs(30),
            connection.turn(request.clone(), CancellationToken::new(), None),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reply.text, REPLY);
        assert_eq!(reply.effort, request.effort);
        assert_eq!(reply.model, request.model);
        let body = calls.try_recv().unwrap();
        assert!(body["tools"].is_null() || body["tools"] == json!([]));
        if model == "gpt-6.1-sol" {
            assert_eq!(body["model"], model);
            assert_eq!(body["reasoning"]["effort"], "high");
        }
        if let Some(previous) = &request.thread {
            assert_eq!(previous, &reply.thread);
        }
        request.thread = Some(reply.thread);
    }
    assert!(calls.try_recv().is_err());
    wait.store(true, Ordering::SeqCst);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let task = tokio::spawn(async move { connection.turn(request, token, None).await });
    timeout(Duration::from_secs(10), calls.recv())
        .await
        .unwrap()
        .unwrap();
    cancel.cancel();
    assert_eq!(
        timeout(Duration::from_secs(20), task)
            .await
            .unwrap()
            .unwrap(),
        Err(Error::Interrupted)
    );
    server.abort();
}

#[tokio::test]
#[ignore = "requires Linux bubblewrap and a system installation of Codex"]
async fn installed_codex() {
    if run_isolated("installed_codex") {
        return;
    }
    codex_conversation(false).await;
}

#[tokio::test]
#[ignore = "requires Linux bubblewrap and a system installation of Codex"]
async fn installed_codex_with_login() {
    if run_isolated("installed_codex_with_login") {
        return;
    }
    codex_conversation(true).await;
}

async fn codex_conversation(shared: bool) {
    let root = tempdir_in("/state").unwrap();
    let binary = root.path().join("codex");
    fs::write(&binary,format!(
        "#!/bin/sh\nexec /usr/bin/codex \"$@\" -c 'openai_base_url=\"http://{MODEL_SERVER}/v1\"'\n"
    )).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let state_dir = root.path().join("state");
    let home = if shared {
        root.path().join("operator")
    } else {
        state_dir.join("home")
    };
    let login_home = home.join(".codex");
    let connection = if shared {
        fs::create_dir_all(&login_home).unwrap();
        fs::set_permissions(&login_home, fs::Permissions::from_mode(0o700)).unwrap();
        // The delegated runtime must ignore the operator's settings.
        fs::write(login_home.join("config.toml"), "this is invalid TOML").unwrap();
        Connection::CodexWithLogin {
            binary,
            state_dir,
            login_home: login_home.clone(),
        }
    } else {
        Connection::Codex { binary, state_dir }
    };
    assert_eq!(connection.discover().await, Err(Error::Authentication));
    if shared {
        fs::remove_file(login_home.join("config.toml")).unwrap();
    }
    let mut login = Command::new("codex")
        .args([
            "login",
            "--with-api-key",
            "-c",
            "cli_auth_credentials_store=\"file\"",
        ])
        .env("HOME", &home)
        .env("CODEX_HOME", &login_home)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    login
        .stdin
        .take()
        .unwrap()
        .write_all(b"offline-fixture")
        .await
        .unwrap();
    assert!(login.wait().await.unwrap().success());
    if shared {
        fs::write(login_home.join("config.toml"), "this is invalid TOML").unwrap();
    }
    conversation(connection, "gpt-6.1-sol").await;
    if shared {
        assert!(!login_home.join("sessions").exists());
    }
}

#[tokio::test]
#[ignore = "requires Linux bubblewrap and a system installation of OpenCode 2.6"]
async fn installed_opencode() {
    if run_isolated("installed_opencode") {
        return;
    }
    let root = tempdir_in("/state").unwrap();
    let config = root.path().join("home/.config/opencode");
    let work = root.path().join("work");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir(&work).unwrap();
    let settings = json!({
        "update":"disable","share":"disabled","snapshots":false,
        "permissions":[{"action":"*","resource":"*","effect":"deny"}],
        "policies":[{"action":"tool.use","resource":"*","effect":"deny"}],
        "providers":{"mock":{
            "package":"@opencode/ai/providers/openai-compatible",
            "env":["MOCK_API_KEY"],"settings":{"baseURL":format!("http://{MODEL_SERVER}/v1")},
            "models":{"probe":{"name":"Mock","variants":[{"id":"high"}]}}
        }}
    });
    fs::write(config.join("opencode.json"), settings.to_string()).unwrap();
    let mut process = Command::new("opencode")
        .args(["serve", "--hostname", "127.0.0.1", "--port", "18474"])
        .env("OPENCODE_SERVER_PASSWORD", "offline-fixture")
        .env("MOCK_API_KEY", "offline-fixture")
        .env("HOME", root.path().join("home"))
        .current_dir(work)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while TcpStream::connect(OPENCODE_SERVER).await.is_err() {
            assert!(process.try_wait().unwrap().is_none());
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let mut connection = Connection::OpenCode {
        endpoint: format!("http://{OPENCODE_SERVER}"),
        password: None,
    };
    assert_eq!(connection.discover().await, Err(Error::Authentication));
    if let Connection::OpenCode { password, .. } = &mut connection {
        *password = Some("offline-fixture".into());
    }
    conversation(connection, "mock/probe").await;
    process.kill().await.unwrap();
}
