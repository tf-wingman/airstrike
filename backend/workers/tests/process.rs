#![cfg(unix)]

use std::{path::Path, time::Duration};

use airstrike_model::Task;
use airstrike_workers::{CommandSpec, Invocation, OutcomeState, Worker, WorkerProfile};
use tokio::{sync::mpsc, time::timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn fixture(root: &Path, script: &str) -> (Worker, Invocation) {
    let command = CommandSpec {
        executable: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: [
            ("KEY".into(), "fixture-value".into()),
            ("MARKER".into(), root.join("marker").display().to_string()),
        ]
        .into(),
        trusted: true,
        ..Default::default()
    };
    let worker = Worker::new(
        WorkerProfile {
            identity: "test-host".into(),
            commands: [("check".into(), command)].into(),
            allow_scripts: true,
            ..Default::default()
        },
        root.into(),
    )
    .unwrap();
    let req = Invocation {
        target_id: Uuid::new_v4(),
        attempt_id: Uuid::new_v4(),
        step_id: "run".into(),
        inputs: vec![],
        timeout_ms: 5000,
        task: Task::Command {
            command: "check".into(),
        },
    };
    (worker, req)
}

#[tokio::test]
async fn redacts_across_reads_and_removes_the_private_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, req) = fixture(
        dir.path(),
        r#"
        test "$HOME" = "$PWD" || exit 20
        test -z "$CARGO_MANIFEST_DIR" || exit 21
        printf fixture-
        sleep .04
        echo value
        echo "$KEY" >&2
        pwd > "$MARKER"
        exit 7
    "#,
    );
    let (tx, mut rx) = mpsc::channel(16);
    let result = worker
        .invoke(req.clone(), CancellationToken::new(), Some(tx))
        .await;
    assert_eq!(result.state, OutcomeState::Completed, "{result:?}");
    assert_eq!(result.exit_code, Some(7));
    assert_eq!(result.stdout, "[redacted]\n");
    assert_eq!(result.stderr, "[redacted]\n");
    let workspace = std::fs::read_to_string(dir.path().join("marker")).unwrap();
    assert!(!Path::new(workspace.trim()).exists());
    std::fs::remove_file(dir.path().join("marker")).unwrap();
    let replay = worker.invoke(req, CancellationToken::new(), None).await;
    assert_eq!(replay, result);
    assert!(!dir.path().join("marker").exists());
    while let Some(log) = rx.recv().await {
        assert!(!log.text.contains("fixture-"));
        assert!(!log.text.contains("value"));
    }
}

#[tokio::test]
async fn json_lines_are_redacted_in_both_pipes_before_receipt_replay() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, req) = fixture(
        dir.path(),
        r#"
        printf '%s\r\n' '{"tok\u0065n":"private-output"}' '{"id":1}'
        printf '%s\n' '{"id":2}' '{"label":"fixt\u0075re-value"}' >&2
    "#,
    );
    let (tx, mut rx) = mpsc::channel(16);
    let result = worker
        .invoke(req.clone(), CancellationToken::new(), Some(tx))
        .await;
    assert_eq!(result.state, OutcomeState::Completed);
    assert_eq!(
        result.stdout,
        "{\"token\":\"[redacted]\"}\r\n{\"id\":1}\r\n"
    );
    assert_eq!(result.stderr, "{\"id\":2}\n{\"label\":\"[redacted]\"}\n");
    let mut stdout = String::new();
    let mut stderr = String::new();
    while let Some(frame) = rx.recv().await {
        match frame.stream.as_str() {
            "stdout" => stdout.push_str(&frame.text),
            "stderr" => stderr.push_str(&frame.text),
            _ => {}
        }
    }
    assert_eq!(result.stdout, stdout);
    assert_eq!(result.stderr, stderr);
    assert_eq!(worker.receipt(&req).await.unwrap(), Some(result));
}

#[tokio::test]
async fn cancellation_preserves_partial_output_and_stops_the_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, req) = fixture(
        dir.path(),
        r#"
        (sleep .3 && echo escaped > "$MARKER") &
        echo ready
        wait
    "#,
    );
    let (tx, mut rx) = mpsc::channel(8);
    let cancel = CancellationToken::new();
    let task = tokio::spawn({
        let cancel = cancel.clone();
        async move { worker.invoke(req, cancel, Some(tx)).await }
    });
    let first = timeout(Duration::from_secs(3), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.text, "ready\n");
    cancel.cancel();
    let result = task.await.unwrap();
    assert_eq!(result.state, OutcomeState::Aborted, "{result:?}");
    assert_eq!(result.stdout, first.text);
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(!dir.path().join("marker").exists());
}

#[tokio::test]
async fn a_stalled_or_flooding_command_cannot_report_a_product_result() {
    let dir = tempfile::tempdir().unwrap();
    for (script, expected) in [
        ("sleep 5", "timed out"),
        ("head -c 70000 /dev/zero", "64 KiB"),
    ] {
        let (worker, mut req) = fixture(dir.path(), script);
        if expected == "timed out" {
            req.timeout_ms = 40;
        }
        let result = worker.invoke(req, CancellationToken::new(), None).await;
        assert_eq!(result.state, OutcomeState::Error, "{result:?}");
        assert!(result.message.contains(expected), "{result:?}");
        assert_eq!(result.exit_code, None);
        assert!(result.stdout.len() <= 64 * 1024);
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn scripts_execute_only_inside_a_namespace_and_never_inherit_command_env() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, mut req) = fixture(dir.path(), "exit 90");
    if !worker.binding("host").sandbox {
        return;
    }
    req.task = Task::Script {
        script: r#"
        test -z "$KEY" && test "$PWD" = "/work" && test ! -e /etc/passwd || exit 1
        echo isolated
        exit 4
    "#
        .into(),
    };
    let result = worker.invoke(req, CancellationToken::new(), None).await;
    assert_eq!(result.state, OutcomeState::Completed, "{result:?}");
    assert_eq!(result.exit_code, Some(4));
    assert_eq!(result.stdout, "isolated\n");
}
