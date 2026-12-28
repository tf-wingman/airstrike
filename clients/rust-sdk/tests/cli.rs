mod support;

use std::process::Stdio;
use support::{ok, server};
use tokio::{io::AsyncWriteExt, process::Command};
use uuid::Uuid;

fn cli(url: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_airstrike"));
    command
        .env("AIRSTRIKE_URL", url)
        .env("AIRSTRIKE_TOKEN", "private-token")
        .env_remove("AIRSTRIKE_TOKEN_FILE");
    command
}

#[tokio::test]
async fn create_and_import_via_stdin_then_export_the_definition() {
    let target = Uuid::new_v4().to_string();
    let key = Uuid::new_v4().to_string();
    let (url, requests) = server([
        ok(&format!(r#"{{"id":"{target}"}}"#)),
        ok("{}"),
        ok(r#"{"definition":{"hosts":[{"key":"demo"}]}}"#),
    ])
    .await;
    let created = cli(&url)
        .args(["create", "Example", "--source-revision", "v1"])
        .output()
        .await
        .unwrap();
    assert!(created.status.success());
    let json: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    assert_eq!(json["id"], target);

    let mut importer = cli(&url)
        .args([
            "import",
            &target,
            "-",
            "--revision",
            "3",
            "--reason",
            "Add Host",
            "--request-key",
            &key,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    importer
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"hosts":[{"key":"demo"}]}"#)
        .await
        .unwrap();
    assert!(importer.wait_with_output().await.unwrap().status.success());
    let exported = cli(&url)
        .args(["definition", &target])
        .output()
        .await
        .unwrap();
    let definition: serde_json::Value = serde_json::from_slice(&exported.stdout).unwrap();
    assert_eq!(definition["hosts"][0]["key"], "demo");

    let requests = requests.await.unwrap();
    assert_eq!(requests[0].line, "POST /api/v1/targets HTTP/1.1");
    assert_eq!(requests[1].headers["idempotency-key"], key);
    let edit: serde_json::Value = serde_json::from_str(&requests[1].body).unwrap();
    assert_eq!(edit["revision"], 3);
    assert_eq!(edit["definition"], definition);
}

#[tokio::test]
async fn unknown_delivery_and_conflict_have_distinct_exit_codes() {
    let (url, requests) = server([String::new(), "HTTP/1.1 409 Conflict\r\n\r\n".into()]).await;
    let unknown = cli(&url).args(["create", "demo"]).output().await.unwrap();
    assert_eq!(unknown.status.code(), Some(3));
    let conflict = cli(&url).args(["create", "demo"]).output().await.unwrap();
    assert_eq!(conflict.status.code(), Some(4));
    let requests = requests.await.unwrap();
    let stderr = String::from_utf8(unknown.stderr).unwrap();
    assert!(stderr.contains(&requests[0].headers["idempotency-key"]));
    assert!(!stderr.contains("private-token"));
    assert!(unknown.stdout.is_empty());
}
