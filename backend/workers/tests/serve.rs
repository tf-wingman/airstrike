//! End-to-end forced-command tests using only local pipes and private fixtures.
#![cfg(unix)]

use std::{
    fs::{self, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

use airstrike_workers::{
    Outcome, OutcomeState,
    ssh::{MAX_REQUEST_BYTES, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tempfile::{NamedTempFile, TempDir};
use uuid::Uuid;

struct Fixture {
    root: TempDir,
    file: NamedTempFile,
    config: Value,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let file = NamedTempFile::new_in(root.path()).unwrap();
        let config = json!({
            "target_id": Uuid::new_v4(),
            "data_dir": root.path().join("worker"),
            "profile": {"identity":"sample-host", "redact":["fixture-private"]}
        });
        fs::write(file.path(), config.to_string()).unwrap();
        Self { root, file, config }
    }

    fn request(&self) -> Value {
        json!({
            "kind":"invoke", "identity":"sample-host",
            "invocation":{
                "target_id":self.config["target_id"], "attempt_id":Uuid::new_v4(),
                "step_id":"exercise", "timeout_ms":8000,
                "task":{"kind":"echo","text":"hello fixture-private"}
            }
        })
    }

    fn launch(&self, bytes: &[u8]) -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_airstrike-worker"))
            .env_clear()
            .env("AIRSTRIKE_WORKER_CONFIG", self.file.path())
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Err(error) = child.stdin.take().unwrap().write_all(bytes) {
            assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
        }
        child
    }

    fn exchange(&self, value: &Value) -> Vec<Response> {
        let output = self
            .launch(format!("{value}\n").as_bytes())
            .wait_with_output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.ends_with('\n'));
        assert!(!stdout.contains("fixture-private"));
        stdout
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn outcome(&self, value: &Value) -> Outcome {
        let mut records = self.exchange(value);
        let Some(Response::Outcome { outcome }) = records.pop() else {
            panic!("missing terminal outcome");
        };
        assert!(records.iter().all(|r| matches!(r, Response::Log { .. })));
        outcome
    }

    fn receipt(&self, value: &Value) -> Outcome {
        let mut lookup = value.clone();
        lookup["kind"] = json!("receipt");
        self.outcome(&lookup)
    }

    fn has_intent(&self) -> bool {
        let receipts = self.root.path().join("worker/receipts");
        fs::read_dir(receipts)
            .into_iter()
            .flatten()
            .flatten()
            .any(|dir| {
                fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .any(|entry| entry.path().extension().is_some_and(|ext| ext == "intent"))
            })
    }
}

fn rejected(output: Output) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(matches!(
        stderr.trim(),
        "Worker configuration rejected" | "Invalid worker request"
    ));
}

#[test]
fn probe_execute_and_recover_use_the_same_private_journal() {
    let host = Fixture::new();
    let probe = host.exchange(&json!({"kind":"probe"}));
    assert!(matches!(&probe[..], [Response::Probe { probe }] if probe.identity == "sample-host"));
    let mut request = host.request();
    assert_eq!(host.receipt(&request).state, OutcomeState::Uncertain);
    assert!(!host.has_intent());
    let mut records = host.exchange(&request);
    let Some(Response::Outcome { outcome }) = records.pop() else {
        panic!("missing outcome");
    };
    assert_eq!(outcome.state, OutcomeState::Completed);
    assert_eq!(outcome.stdout, "hello [redacted]");
    assert!(
        records
            .iter()
            .any(|item| matches!(item, Response::Log {log} if log.text == outcome.stdout))
    );
    assert_eq!(host.receipt(&request), outcome);
    assert_eq!(host.outcome(&request), outcome);
    request["invocation"]["task"]["text"] = json!("a different payload");
    assert_eq!(host.receipt(&request).state, OutcomeState::Uncertain);
    assert_eq!(host.outcome(&request).state, OutcomeState::Blocked);
}

#[test]
fn identity_and_target_checks_precede_effects_and_receipt_reads() {
    let host = Fixture::new();
    let valid = host.request();
    let mut other_host = valid.clone();
    other_host["identity"] = json!("other-host");
    let mut other_target = valid.clone();
    other_target["invocation"]["target_id"] = json!(Uuid::new_v4());
    for request in [&other_host, &other_target] {
        assert_eq!(host.outcome(request).state, OutcomeState::Blocked);
    }
    assert!(!host.has_intent());
    assert_eq!(host.outcome(&valid).state, OutcomeState::Completed);
    for request in [&other_host, &other_target] {
        assert_eq!(host.receipt(request).state, OutcomeState::Uncertain);
    }
}

#[test]
fn named_command_arguments_belong_to_the_remote_operator() {
    let mut host = Fixture::new();
    host.config["profile"]["commands"] = json!({
        "verify": {
            "executable": "/bin/echo",
            "args": ["checked", "fixture-private"],
            "trusted": true
        }
    });
    fs::write(host.file.path(), host.config.to_string()).unwrap();
    let mut request = host.request();
    request["invocation"]["task"] =
        json!({"kind":"command","command":"verify","args":["override"]});
    rejected(
        host.launch(format!("{request}\n").as_bytes())
            .wait_with_output()
            .unwrap(),
    );
    assert!(!host.has_intent());
    request["invocation"]["task"] = json!({"kind":"command","command":"verify"});
    let result = host.outcome(&request);
    assert_eq!(result.state, OutcomeState::Completed);
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.stdout, "checked [redacted]\n");
    assert_eq!(host.receipt(&request), result);
}

#[test]
fn phase_files_cross_the_ordinary_limit_and_bind_the_recovered_receipt() {
    let mut host = Fixture::new();
    host.config["profile"]["commands"] = json!({
        "sizes": {
            "executable": "/usr/bin/wc", "args": ["-c","build.bin","fixture.bin"],
            "inputs": ["build.bin","fixture.bin"], "trusted": true
        }
    });
    fs::write(host.file.path(), host.config.to_string()).unwrap();
    let mut request = host.request();
    request["invocation"]["task"] = json!({"kind":"command","command":"sizes"});
    let bytes = STANDARD.encode(vec![0xff; 800 * 1024]);
    assert!(bytes.len() > MAX_REQUEST_BYTES);
    request["invocation"]["inputs"] = json!([
        {"name":"build.bin","media_type":"application/octet-stream","data":bytes},
        {"name":"fixture.bin","media_type":"application/octet-stream","data":"AAH/"}
    ]);
    let result = host.outcome(&request);
    assert_eq!(result.state, OutcomeState::Completed);
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(
        result.stdout.split_whitespace().take(4).collect::<Vec<_>>(),
        ["819200", "build.bin", "3", "fixture.bin"]
    );
    assert_eq!(host.receipt(&request), result);
    request["invocation"]["inputs"][1]["data"] = json!("AAH+");
    assert_eq!(host.receipt(&request).state, OutcomeState::Uncertain);
    request["invocation"]["inputs"][1]["name"] = json!("build.bin");
    assert_eq!(host.outcome(&request).state, OutcomeState::Blocked);
}

#[test]
fn a_file_only_extends_the_request_by_its_base64_length() {
    let host = Fixture::new();
    let mut request = host.request();
    request["invocation"]["task"] = json!({"kind":"command","command":"unavailable"});
    request["invocation"]["inputs"] = json!([
        {"name":"build.bin","media_type":"application/octet-stream","data":"AA=="}
    ]);
    let mut bytes = request.to_string().into_bytes();
    bytes.resize(MAX_REQUEST_BYTES + 5, b' ');
    bytes.push(b'\n');
    rejected(host.launch(&bytes).wait_with_output().unwrap());
    assert!(!host.has_intent());

    // At exactly 1 MiB of metadata the request reaches the worker. The
    // operator did not grant this command, so it returns a policy refusal.
    bytes.remove(MAX_REQUEST_BYTES);
    let output = host.launch(&bytes).wait_with_output().unwrap();
    assert!(output.status.success());
    let response = serde_json::from_slice::<Response>(&output.stdout).unwrap();
    assert!(
        matches!(response, Response::Outcome{outcome} if outcome.state == OutcomeState::Blocked)
    );
}

#[test]
fn malformed_or_multiple_requests_never_start_work_or_disclose_input() {
    let host = Fixture::new();
    let request = host.request();
    let mut padded = br#"{"kind":"probe"}"#.to_vec();
    padded.resize(MAX_REQUEST_BYTES + 1, b' ');
    padded.push(b'\n');
    for bytes in [
        padded,
        format!("{request}\n{request}\n").into_bytes(),
        request.to_string().into_bytes(),
        b"{\"kind\":\"probe\",\"fixture-private\":true}\n".to_vec(),
        b"fixture-private\n".to_vec(),
    ] {
        rejected(host.launch(&bytes).wait_with_output().unwrap());
    }
    assert!(!host.has_intent());
}

#[test]
fn worker_requires_named_records_and_distinct_decoded_keys_before_dispatch() {
    let host = Fixture::new();
    let mut request = host.request();
    request["invocation"]["task"] = json!(["echo", "fixture-private", 0]);
    let positional_task = request.to_string();
    let task = json!({"kind":"echo", "text":"fixture-private"});
    request["invocation"] = json!([
        host.config["target_id"],
        Uuid::new_v4(),
        "exercise",
        task,
        8000
    ]);
    let mut browser = host.request();
    browser["invocation"]["task"] = json!({
        "kind":"browser", "url":"https://example.com",
        "steps":[{"op":"fill","selector":"#body","value":"fixture-private"}]
    });
    let duplicate = browser.to_string().replace(
        r#""value":"fixture-private""#,
        r#""value":"fixture-private","valu\u0065":"ignored""#,
    );
    let mut positional_file = host.request();
    positional_file["invocation"]["task"] = json!({"kind":"command","command":"verify"});
    positional_file["invocation"]["inputs"] =
        json!([["build.bin", "application/octet-stream", "AA=="]]);
    for invalid in [
        r#"["probe"]"#.into(),
        positional_task,
        request.to_string(),
        positional_file.to_string(),
        duplicate,
    ] {
        rejected(
            host.launch(format!("{invalid}\n").as_bytes())
                .wait_with_output()
                .unwrap(),
        );
    }
    assert!(!host.has_intent());
}

#[test]
fn worker_profile_rejects_ambiguous_command_grants() {
    let host = Fixture::new();
    let mut config = host.config.clone();
    config["profile"]["commands"] = json!({"verify":{"executable":"/usr/bin/true"}});
    let duplicate = config.to_string().replace(
        r#""verify":"#,
        r#""v\u0065rify":{"executable":"/usr/bin/false"},"verify":"#,
    );
    config["profile"]["commands"]["verify"] = json!(["/usr/bin/true", [], {}, true]);
    for invalid in [duplicate, config.to_string()] {
        fs::write(host.file.path(), invalid).unwrap();
        rejected(
            host.launch(b"{\"kind\":\"probe\"}\n")
                .wait_with_output()
                .unwrap(),
        );
    }
    assert!(!host.has_intent());
}

#[test]
fn configuration_is_private_local_only_and_bound_to_one_real_target_id() {
    let host = Fixture::new();
    let probe = b"{\"kind\":\"probe\"}\n";
    let mut nested = host.config.clone();
    nested["profile"]["ssh"] = json!({
        "host":"worker.example.org","user":"runner","identity_file":"/fixture/key","known_hosts":"/fixture/pins"
    });
    let mut relative = host.config.clone();
    relative["data_dir"] = json!("relative");
    let mut missing = host.config.clone();
    missing["target_id"] = json!(Uuid::nil());
    for config in [nested, relative, missing] {
        fs::write(host.file.path(), config.to_string()).unwrap();
        rejected(host.launch(probe).wait_with_output().unwrap());
    }
    fs::write(host.file.path(), host.config.to_string()).unwrap();
    fs::set_permissions(host.file.path(), Permissions::from_mode(0o644)).unwrap();
    rejected(host.launch(probe).wait_with_output().unwrap());
}

#[test]
fn hangup_or_closed_output_cancels_work_and_leaves_a_readable_receipt() {
    for hangup in [true, false] {
        let host = Fixture::new();
        let mut request = host.request();
        request["invocation"]["task"]["delay_ms"] = json!(4000);
        let mut child = host.launch(format!("{request}\n").as_bytes());
        let start = Instant::now();
        while !host.has_intent() {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        }
        if hangup {
            // SAFETY: this is our unreaped fixture child.
            assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGHUP) }, 0);
        } else {
            drop(child.stdout.take());
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.success(), hangup);
        assert_eq!(host.receipt(&request).state, OutcomeState::Aborted);
    }
}
