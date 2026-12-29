#![cfg(unix)]

use airstrike_providers::{Connection, Error, Event, Turn};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
use tempfile::{TempDir, tempdir};
use tokio::{sync::mpsc, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

// A real stdio child exercises environment isolation and process boundaries.
// No network, additional runtimes or provider installation needed.
const SERVER: &str = r#"#!/bin/sh
set -eu
test "$1" = app-server
test "$2" = --stdio
test "$CODEX_HOME" = "$HOME/.codex"
test -z "${OPENAI_API_KEY:-}"
printf '%s\n' "$@" >"$HOME/args"
read_request() {
  IFS= read -r request || exit 0
  printf '%s\n' "$request" >> "$HOME/requests"
}
read_request
echo '{"id":1,"result":{"userAgent":"airstrike/0.180.0 (test)","codexHome":"'"$CODEX_HOME"'"}}'
read_request
read_request
echo '{"id":2,"result":{"account":{"type":"chatgpt","email":"private@example.invalid"},"userId":"fake-id"}}'
read_request
echo '{"id":3,"result":{"data":[{"model":"small","displayName":"Small","supportedReasoningEfforts":[]},{"hidden":true,"model":"hidden"}],"nextCursor":"cursor-two"}}'
read_request
echo '{"id":4,"result":{"data":[{"model":"gpt-6.1-sol","displayName":"Sol","supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"}],"nextCursor":null}}'
read_request
echo '{"id":5,"result":{"thread":{"id":"thread-1","status":{"type":"idle"}},"approvalPolicy":"never","cwd":"'"$PWD"'","sandbox":{"type":"readOnly","networkAccess":false},"model":"gpt-6.1-sol","reasoningEffort":"high","instructionSources":[]}}'
read_request
"#;

const START: &str = r#"
echo '{"id":6,"result":{"turn":{"id":"turn-1","status":"inProgress"}}}'
"#;

const SUCCESS: &str = r#"
echo '{"id":6,"method":"item/commandExecution/requestApproval","params":{"threadId":"thread-1","turnId":"turn-1","command":"sensitive"}}'
read_request
echo '{"id":"tool","method":"item/tool/call","params":{"threadId":"other"}}'
read_request
echo '{"method":"turn/completed","params":{"threadId":"other","turn":{"id":"turn-1","status":"failed"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"turn-1","item":{"id":"r","type":"reasoning","text":"secret"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"turn-1","item":{"id":"1","type":"agentMessage","phase":"final_answer","text":"ready"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"turn-1","item":{"id":"1","type":"agentMessage","phase":"final_answer","text":"ready"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"turn-1","item":{"id":"2","type":"agentMessage","phase":"commentary","text":"in progress"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"other","item":{"id":"3","type":"agentMessage","text":"unrelated"}}}'
echo '{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","status":"completed","items":[]}}}'
"#;

fn setup(script: &str) -> (TempDir, Connection) {
    let directory = tempdir().unwrap();
    let binary = directory.path().join("codex");
    fs::write(&binary, script).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let connection = Connection::Codex {
        binary,
        state_dir: directory.path().join("target"),
    };
    (directory, connection)
}

fn calls(directory: &TempDir) -> Vec<Value> {
    fs::read_to_string(directory.path().join("target/home/requests"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn request() -> Turn {
    Turn {
        target_id: Uuid::new_v4(),
        thread: None,
        model: "gpt-6.1-sol".into(),
        effort: Some("high".into()),
        instructions: "Explain the test failure.".into(),
        prompt: "Which check failed?".into(),
    }
}

#[tokio::test]
async fn reads_all_pages_without_a_model_call() {
    let (directory, connection) = setup(SERVER);
    let catalog = connection.discover().await.unwrap();
    assert_eq!(catalog.version, "0.180.0");
    assert_eq!(catalog.models.len(), 2);
    assert_eq!(catalog.models[1].efforts, ["high"]);
    let recorded = calls(&directory);
    assert_eq!(recorded.len(), 5);
    assert_eq!(recorded[0]["method"], "initialize");
    assert_eq!(recorded[1]["method"], "initialized");
    assert_eq!(recorded[2]["method"], "account/read");
    assert_eq!(recorded[3]["method"], "model/list");
    assert_eq!(recorded[4]["params"]["cursor"], "cursor-two");
    let args = fs::read_to_string(directory.path().join("target/home/args")).unwrap();
    assert!(args.contains("features.shell_tool=false"));
    assert!(args.contains("features.hooks=false"));
    assert!(args.contains("mcp_servers={}"));
}

#[tokio::test]
async fn creates_and_resumes_a_thread_rejecting_tools_and_filtering_visible_output() {
    let (directory, connection) = setup(&[SERVER, START, SUCCESS].concat());
    let mut turn = request();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let reply = connection
        .turn(turn.clone(), CancellationToken::new(), Some(tx))
        .await
        .unwrap();
    assert_eq!(reply.thread.id, "thread-1");
    assert_eq!(reply.thread.target_id, turn.target_id);
    assert_eq!(reply.text, "ready");
    assert_eq!(reply.effort, turn.effort);
    assert!(!serde_json::to_string(&reply).unwrap().contains("private@"));
    assert_eq!(rx.recv().await, Some(Event::Thread(reply.thread.clone())));
    assert_eq!(rx.recv().await, Some(Event::Started("turn-1".into())));
    assert_eq!(rx.recv().await, Some(Event::PermissionDenied));
    assert_eq!(rx.recv().await, Some(Event::Delta("ready".into())));
    assert_eq!(rx.recv().await, None);

    let recorded = calls(&directory);
    assert_eq!(recorded[5]["method"], "thread/start");
    assert_eq!(recorded[5]["params"]["approvalPolicy"], "never");
    assert_eq!(recorded[5]["params"]["sandbox"], "read-only");
    assert_eq!(recorded[6]["method"], "turn/start");
    assert_eq!(recorded[6]["params"]["effort"], "high");
    assert_eq!(recorded[6]["params"]["input"][0]["text"], turn.prompt);
    assert_eq!(recorded[7], json!({"id":6,"result":{"decision":"decline"}}));
    assert_eq!(recorded[8]["error"]["code"], -32601);

    turn.thread = Some(reply.thread.clone());
    let resumed = connection
        .turn(turn.clone(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(resumed.thread, reply.thread);
    let recorded = calls(&directory);
    assert_eq!(recorded[14]["method"], "thread/resume");
    assert_eq!(recorded[14]["params"]["threadId"], "thread-1");

    turn.target_id = Uuid::new_v4();
    assert_eq!(
        connection.turn(turn, CancellationToken::new(), None).await,
        Err(Error::Binding)
    );
    assert_eq!(calls(&directory).last().unwrap()["method"], "account/read");
}

#[tokio::test]
async fn a_fast_terminal_notification_can_beat_the_turn_receipt() {
    let early = r#"
echo '{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"previous","status":"failed"}}}'
echo '{"method":"item/completed","params":{"threadId":"thread-1","turnId":"turn-1","item":{"type":"agentMessage","text":"fast reply"}}}'
echo '{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","status":"completed"}}}'
"#;
    let (_directory, connection) = setup(&[SERVER, early, START].concat());
    let result = connection
        .turn(request(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(result.text, "fast reply");
    assert_eq!(result.turn_id, "turn-1");
}

#[tokio::test]
async fn closes_stdio_and_waits_for_the_server_to_flush_thread_history() {
    let script = [
        SERVER,
        START,
        SUCCESS,
        "cat > /dev/null\n: > \"$HOME/flushed\"\n",
    ]
    .concat();
    let (directory, connection) = setup(&script);
    connection
        .turn(request(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert!(directory.path().join("target/home/flushed").is_file());
}

#[tokio::test]
async fn rechecks_availability_and_effective_choices_before_submitting() {
    let (directory, connection) = setup(SERVER);
    let mut turn = request();
    turn.effort = Some("too-high".into());
    assert_eq!(
        connection.turn(turn, CancellationToken::new(), None).await,
        Err(Error::EffortUnavailable)
    );
    assert_eq!(calls(&directory).last().unwrap()["method"], "model/list");

    let (directory, connection) = setup(&SERVER.replace(
        "\"reasoningEffort\":\"high\",\"instructionSources\"",
        "\"reasoningEffort\":\"low\",\"instructionSources\"",
    ));
    assert_eq!(
        connection
            .turn(request(), CancellationToken::new(), None)
            .await,
        Err(Error::Mismatch)
    );
    assert_eq!(calls(&directory).last().unwrap()["method"], "thread/start");
}

#[tokio::test]
async fn an_interrupt_needs_a_matching_terminal_event_and_still_denies_approvals() {
    let cancellation = r#"
read_request
echo '{"id":7,"result":{}}'
echo '{"id":"late","method":"item/permissions/requestApproval","params":{"threadId":"thread-1","turnId":"turn-1"}}'
read_request
echo '{"method":"turn/completed","params":{"threadId":"thread-1","turn":{"id":"turn-1","status":"interrupted"}}}'
"#;
    let (directory, connection) = setup(&[SERVER, START, cancellation].concat());
    let token = CancellationToken::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let interrupt = token.clone();
    let task = tokio::spawn(async move { connection.turn(request(), token, Some(tx)).await });
    assert!(matches!(rx.recv().await, Some(Event::Thread(_))));
    assert_eq!(rx.recv().await, Some(Event::Started("turn-1".into())));
    interrupt.cancel();
    let result = timeout(Duration::from_secs(4), task)
        .await
        .unwrap()
        .unwrap();
    assert!(result.unwrap_err().is_interrupted());
    let recorded = calls(&directory);
    assert_eq!(recorded[7]["method"], "turn/interrupt");
    assert_eq!(
        recorded[7]["params"],
        json!({"turnId":"turn-1","threadId":"thread-1"})
    );
    assert_eq!(
        recorded[8]["result"],
        json!({"permissions":{},"scope":"turn"})
    );
}

#[tokio::test]
async fn disconnection_after_submission_remains_uncertain_and_never_retries() {
    for script in [SERVER.to_owned(), [SERVER, START].concat()] {
        let (directory, connection) = setup(&script);
        let result = connection
            .turn(request(), CancellationToken::new(), None)
            .await;
        assert!(result.unwrap_err().is_uncertain());
        assert_eq!(
            calls(&directory)
                .iter()
                .filter(|call| call["method"] == "turn/start")
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn refuses_pre_cancelled_work_and_unmanaged_configuration() {
    let (directory, connection) = setup(SERVER);
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(
        connection.turn(request(), token, None).await,
        Err(Error::Interrupted)
    );
    assert!(!directory.path().join("target").exists());
    connection.discover().await.unwrap();
    fs::write(
        directory.path().join("target/home/.codex/config.toml"),
        "# local settings",
    )
    .unwrap();
    assert_eq!(connection.discover().await, Err(Error::Configuration));
}

#[tokio::test]
async fn dedicated_login_refuses_unmanaged_references_and_public_credentials() {
    let (directory, connection) = setup(SERVER);
    connection.discover().await.unwrap();
    let home = directory.path().join("target/home/.codex");
    let other = directory.path().join("unrelated");
    fs::write(&other, "fixture").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).unwrap();
    for name in ["auth.json", "auth.lock", "auth.json.lock"] {
        let file = home.join(name);
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert_eq!(connection.discover().await, Err(Error::Configuration));
        fs::remove_file(&file).unwrap();
        fs::hard_link(&other, &file).unwrap();
        assert_eq!(connection.discover().await, Err(Error::Configuration));
        fs::remove_file(file).unwrap();
    }
    let auth = home.join("auth.json");
    fs::rename(&other, &auth).unwrap();
    fs::set_permissions(&auth, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(connection.discover().await, Err(Error::Configuration));
    fs::set_permissions(auth, fs::Permissions::from_mode(0o600)).unwrap();
    connection.discover().await.unwrap();
}

fn shared() -> (TempDir, Connection, std::path::PathBuf) {
    let (root, _) = setup(SERVER);
    let login_home = root.path().join("account");
    fs::create_dir(&login_home).unwrap();
    fs::set_permissions(&login_home, fs::Permissions::from_mode(0o700)).unwrap();
    let connection = Connection::CodexWithLogin {
        binary: root.path().join("codex"),
        state_dir: root.path().join("target"),
        login_home: login_home.clone(),
    };
    (root, connection, login_home)
}

fn mock_login(path: &std::path::Path) {
    let file = path.join("fixture");
    fs::write(&file, "fictional account").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    fs::rename(file, path.join("auth.json")).unwrap();
}

#[tokio::test]
async fn account_grant_preserves_rotation_without_importing_providers_or_history() {
    let (root, connection, account) = shared();
    assert_eq!(connection.discover().await, Err(Error::Authentication));
    mock_login(&account);
    for name in ["config.toml", "hooks.json", "AGENTS.md", "sessions"] {
        fs::write(account.join(name), "private").unwrap();
    }
    let (first, second) = tokio::join!(connection.discover(), connection.discover());
    assert_eq!(first.unwrap(), second.unwrap());
    let home = root.path().join("target/home/.codex");
    for name in ["auth.json", "auth.lock", "auth.json.lock"] {
        assert_eq!(fs::read_link(home.join(name)).unwrap(), account.join(name));
    }
    assert_eq!(fs::read_dir(&home).unwrap().count(), 3);
    mock_login(&account);
    connection.discover().await.unwrap();
    fs::remove_file(account.join("auth.json")).unwrap();
    assert_eq!(connection.discover().await, Err(Error::Authentication));
    let transcript = fs::read_to_string(root.path().join("target/home/requests")).unwrap();
    assert!(!transcript.contains("account/auth"));
    assert!(!transcript.contains("fictional account"));
}

#[tokio::test]
async fn account_grant_refuses_private_file_substitution_or_a_different_login() {
    let (root, connection, account) = shared();
    mock_login(&account);
    let home = root.path().join("target/home/.codex");
    fs::set_permissions(&account, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(connection.discover().await, Err(Error::Configuration));
    fs::set_permissions(&account, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(account.join("auth.json"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(connection.discover().await, Err(Error::Configuration));
    mock_login(&account);
    std::os::unix::fs::symlink(root.path().join("unrelated"), account.join("auth.lock")).unwrap();
    assert_eq!(connection.discover().await, Err(Error::Configuration));
    fs::remove_file(account.join("auth.lock")).unwrap();
    mock_login(&home);
    assert_eq!(connection.discover().await, Err(Error::Configuration));
    assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    fs::remove_file(home.join("auth.json")).unwrap();
    connection.discover().await.unwrap();
    for name in ["auth.json", "auth.lock", "auth.json.lock"] {
        let link = home.join(name);
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(root.path().join("unrelated"), &link).unwrap();
        assert_eq!(connection.discover().await, Err(Error::Configuration));
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(account.join(name), link).unwrap();
    }
}
