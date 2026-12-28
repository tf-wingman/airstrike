//! Private command-to-command evidence. No Target checkout or network.
#![cfg(unix)]

use std::path::Path;

use airstrike_model::Task;
use airstrike_workers::{
    CommandSpec, Invocation, MAX_INPUT_BYTES, OutcomeState, Worker, WorkerFile, WorkerProfile,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn spec(script: &str, inputs: &[&str]) -> CommandSpec {
    CommandSpec {
        executable: "/bin/sh".into(),
        args: vec!["-ec".into(), script.into()],
        env: [("CREDENTIAL".into(), "env-sensitive".into())].into(),
        trusted: true,
        inputs: inputs.iter().map(|name| name.to_string()).collect(),
        ..Default::default()
    }
}

fn profile(spec: CommandSpec) -> WorkerProfile {
    WorkerProfile {
        identity: "host".into(),
        commands: [("phase".into(), spec)].into(),
        redact: vec!["profile-sensitive".into()],
        ..Default::default()
    }
}

fn file(name: &str, data: &[u8]) -> WorkerFile {
    WorkerFile {
        name: name.into(),
        media_type: "application/octet-stream".into(),
        data: data.to_vec(),
    }
}

fn request(id: &str, inputs: Vec<WorkerFile>) -> Invocation {
    Invocation {
        target_id: Uuid::new_v4(),
        attempt_id: Uuid::new_v4(),
        step_id: id.into(),
        inputs,
        task: Task::Command {
            command: "phase".into(),
        },
        timeout_ms: 5000,
    }
}

#[test]
fn profile_requires_unique_possible_phase_inputs() {
    let dir = tempfile::tempdir().unwrap();
    for mut grant in [
        spec("exit 0", &["../build.bin"]),
        spec("exit 0", &["output.bin"]),
        spec("exit 0", &["build.bin", "build.bin"]),
        spec("exit 0", &["build.bin", "fixture.bin", "build.bin"]),
        spec("exit 0", &["fixture.bin"]),
    ] {
        grant.publish = grant.inputs == ["fixture.bin"];
        assert!(Worker::new(profile(grant), dir.path().into()).is_err());
    }
}

#[tokio::test]
async fn rejects_misrouted_and_sensitive_inputs_before_effects() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("launched");
    let mut grant = spec("touch \"$MARKER\"", &["build.bin"]);
    grant
        .env
        .insert("MARKER".into(), marker.display().to_string());
    let worker = Worker::new(profile(grant), dir.path().into()).unwrap();
    let good = file("build.bin", b"application");
    let mut wrong_type = good.clone();
    wrong_type.media_type = "text/plain".into();
    let mut noncommand = request("test", vec![good.clone()]);
    noncommand.task = Task::default();
    for req in [
        noncommand,
        request("_build", vec![good.clone()]),
        request("_fixture", vec![file("fixture.bin", b"bad")]),
        request("test", vec![]),
        request("test", vec![good.clone(), good.clone()]),
        request("test", vec![file("fixture.bin", b"wrong")]),
        request("test", vec![file("../build.bin", b"escape")]),
        request("test", vec![wrong_type]),
        request("test", vec![file("build.bin", b"")]),
        request(
            "test",
            vec![file("build.bin", &vec![1; MAX_INPUT_BYTES + 1])],
        ),
        request(
            "test",
            vec![file("build.bin", b"\xffprofile-sensitive\x00")],
        ),
        request("test", vec![file("build.bin", b"\x00env-sensitive\xff")]),
    ] {
        let result = worker.invoke(req, CancellationToken::new(), None).await;
        assert_eq!(result.state, OutcomeState::Blocked, "{result:?}");
        assert!(result.files.is_empty());
        assert!(!marker.exists());
    }
}

#[tokio::test]
async fn stages_exact_ordered_inputs_and_binds_receipts_to_bytes() {
    let dir = tempfile::tempdir().unwrap();
    for trusted in [true, false] {
        if !trusted && !Path::new("/usr/bin/bwrap").exists() {
            continue;
        }
        let mut grant = spec(
            r#"
            test "$(cat build.bin)" = application
            test "$(cat fixture.bin)" = dataset
            test ! -e output.bin
            printf ready
            "#,
            &["fixture.bin", "build.bin"],
        );
        grant.trusted = trusted;
        let worker = Worker::new(profile(grant), dir.path().into()).unwrap();
        let mut req = request(
            "run",
            vec![
                file("build.bin", b"application"),
                file("fixture.bin", b"dataset"),
            ],
        );
        let denied = worker
            .invoke(req.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(denied.state, OutcomeState::Blocked);
        req.attempt_id = Uuid::new_v4();
        req.inputs.reverse();
        let result = worker
            .invoke(req.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(result.state, OutcomeState::Completed, "{result:?}");
        assert_eq!(result.exit_code, Some(0), "{result:?}");
        assert_eq!(result.stdout, "ready");
        assert_eq!(worker.receipt(&req).await.unwrap(), Some(result));
        req.inputs[1].data[0] ^= 1;
        assert!(worker.receipt(&req).await.is_err());
        let conflict = worker.invoke(req, CancellationToken::new(), None).await;
        assert_eq!(conflict.state, OutcomeState::Blocked);
    }
}
