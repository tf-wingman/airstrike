//! Exercise the actual adapter and Chromium against a loopback-only page.
//! See backend/workers/README.md for prerequisites and the test command.

#![cfg(unix)]

use std::{path::PathBuf, time::Duration};

use airstrike_model::Task;
use airstrike_workers::{BrowserConfig, Invocation, OutcomeState, Worker, WorkerProfile};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs AIRSTRIKE_TEST_NODE, browser npm dependencies and system Chromium"]
async fn chromium_observes_a_click_and_returns_verified_png_evidence() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let page = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut request = [0; 4096];
                if socket.read(&mut request).await.is_ok() {
                    let body = r#"<!doctype html><h1>Before</h1><button onclick="document.querySelector('h1').textContent='After'">Apply</button>"#;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                }
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let profile = WorkerProfile {
        identity: "browser".into(),
        allowed_origins: vec![origin.clone()],
        browser: Some(BrowserConfig {
            executable: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("browser/bin/airstrike-browser.mjs"),
            node: std::env::var_os("AIRSTRIKE_TEST_NODE")
                .expect("Set AIRSTRIKE_TEST_NODE to the absolute Node executable")
                .into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let worker = Worker::new(profile, dir.path().into()).unwrap();
    assert!(worker.probe().await.unwrap().browser);
    let req = Invocation {
        target_id: Uuid::new_v4(),
        attempt_id: Uuid::new_v4(),
        timeout_ms: 20_000,
        step_id: "page".into(),
        task: Task::Browser {
            url: origin,
            steps: vec![
                json!({"id":"apply","op":"click","selector":{"role":"button","name":"Apply"}}),
                json!({"op":"text","selector":"h1","value":"After"}),
            ],
            screenshot: true,
        },
    };
    let (tx, mut rx) = mpsc::channel(16);
    let outcome = tokio::time::timeout(
        Duration::from_secs(25),
        worker.invoke(req.clone(), CancellationToken::new(), Some(tx)),
    )
    .await
    .unwrap();
    page.abort();
    assert_eq!(
        outcome.state,
        OutcomeState::Completed,
        "{}",
        outcome.message
    );
    assert_eq!(outcome.exit_code, Some(0), "{}", outcome.stdout);
    assert_eq!(outcome.http_status, Some(200));
    assert_eq!(outcome.data["status"], "pass");
    assert_eq!(outcome.data["steps"][1]["id"], "apply");
    assert_eq!(outcome.files.len(), 1);
    assert_eq!(outcome.files[0].name, "browser.png");
    assert!(outcome.files[0].data.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(
        worker.receipt(&req).await.unwrap().unwrap().files,
        outcome.files
    );
    while let Some(log) = rx.recv().await {
        assert!(!log.text.contains("After") && !log.text.contains("127.0.0.1"));
    }
}
