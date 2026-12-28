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

fn publisher(script: &str, inputs: &[&str]) -> CommandSpec {
    CommandSpec {
        publish: true,
        ..spec(script, inputs)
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

#[tokio::test]
async fn build_and_fixture_publish_exact_binary_bytes_across_private_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    for trusted in [true, false] {
        if !trusted && !Path::new("/usr/bin/bwrap").exists() {
            continue;
        }
        let mut build = publisher(r"printf 'a\000\377b' > output.bin", &[]);
        build.trusted = trusted;
        let builder = Worker::new(profile(build), dir.path().into()).unwrap();
        let req = request("_build", vec![]);
        let result = builder
            .invoke(req.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(result.state, OutcomeState::Completed, "{result:?}");
        assert_eq!(result.files, [file("build.bin", b"a\0\xffb")]);
        assert_eq!(builder.receipt(&req).await.unwrap(), Some(result.clone()));

        let mut prepare = publisher(
            "cat build.bin > output.bin; printf tag >> output.bin",
            &["build.bin"],
        );
        prepare.trusted = trusted;
        let preparer = Worker::new(profile(prepare), dir.path().into()).unwrap();
        let fixture = Invocation {
            step_id: "_fixture".into(),
            inputs: result.files,
            ..req
        };
        let ready = preparer
            .invoke(fixture.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(ready.state, OutcomeState::Completed, "{ready:?}");
        assert_eq!(ready.files, [file("fixture.bin", b"a\0\xffbtag")]);
        let replay = preparer
            .invoke(fixture, CancellationToken::new(), None)
            .await;
        assert_eq!(replay, ready);
    }
}

#[tokio::test]
async fn publication_ignores_failed_steps_and_requires_a_setup_phase() {
    let dir = tempfile::tempdir().unwrap();
    let worker = Worker::new(
        profile(publisher("printf data > output.bin; exit 7", &[])),
        dir.path().into(),
    )
    .unwrap();
    let denied = worker
        .invoke(request("test", vec![]), CancellationToken::new(), None)
        .await;
    assert_eq!(denied.state, OutcomeState::Blocked);
    assert_eq!(denied.exit_code, None);
    let failed = worker
        .invoke(request("_build", vec![]), CancellationToken::new(), None)
        .await;
    assert_eq!(failed.state, OutcomeState::Completed);
    assert_eq!(failed.exit_code, Some(7));
    assert!(failed.files.is_empty());
}

#[tokio::test]
async fn invalid_or_sensitive_outputs_never_enter_the_receipt() {
    let dir = tempfile::tempdir().unwrap();
    for script in [
        "exit 0",
        "rm output.bin",
        "printf data > output.bin; ln output.bin second",
        "rm output.bin; ln -s /dev/zero output.bin",
        "rm output.bin; mkfifo output.bin",
        "echo replacement > next; mv next output.bin",
        "truncate -s 8388609 output.bin",
        r"printf '\377profile-sensitive\000' > output.bin",
        r#"printf '%s' "$CREDENTIAL" > output.bin"#,
    ] {
        let worker = Worker::new(profile(publisher(script, &[])), dir.path().into()).unwrap();
        let req = request("_build", vec![]);
        let invalid = worker
            .invoke(req.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(invalid.state, OutcomeState::Error, "{script}: {invalid:?}");
        assert_eq!(invalid.exit_code, Some(0));
        assert!(invalid.files.is_empty());
        assert_eq!(worker.receipt(&req).await.unwrap(), Some(invalid));
    }
}

#[tokio::test]
async fn updated_host_masks_withhold_a_previously_publishable_replay() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = profile(publisher("echo note > output.bin", &[]));
    let worker = Worker::new(config.clone(), dir.path().into()).unwrap();
    let req = request("_fixture", vec![]);
    let original = worker
        .invoke(req.clone(), CancellationToken::new(), None)
        .await;
    assert_eq!(original.files, [file("fixture.bin", b"note\n")]);
    config.redact.push("note".into());
    let restarted = Worker::new(config, dir.path().into()).unwrap();
    let held = restarted.receipt(&req).await.unwrap().unwrap();
    assert_eq!(held.state, OutcomeState::Error);
    assert!(held.files.is_empty());
    assert_eq!(
        restarted.invoke(req, CancellationToken::new(), None).await,
        held
    );
}
