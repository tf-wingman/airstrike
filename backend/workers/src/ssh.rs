//! Single-request SSH transport. Only the operator chooses the SSH endpoint.
//! Remote effects may outlive the connection, so a lost reply holds the host.

pub use crate::SshConfig;
use crate::evidence::{MAX_FRAME, MAX_TEXT};
use crate::{Invocation, MAX_INPUT_BYTES, Outcome, Probe, WorkerLog};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::mpsc::Sender,
};
use tokio_util::sync::CancellationToken;

/// Sizes of individual JSON records, excluding the newline delimiter.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
/// The only allowance beyond MAX_REQUEST_BYTES is base64 phase file data.
pub const MAX_REQUEST_WIRE_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 40 * 1024 * 1024;
const MAX_WIRE_BYTES: usize = 48 * 1024 * 1024;
const TRANSPORT_GRACE: Duration = Duration::from_secs(15);

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Probe {},
    Invoke {
        identity: String,
        invocation: Invocation,
    },
    Receipt {
        identity: String,
        invocation: Invocation,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    Probe { probe: Probe },
    Log { log: WorkerLog },
    Outcome { outcome: Outcome },
}

impl SshConfig {
    pub fn validate(&self) -> Result<()> {
        let host = &self.host;
        let dns_name = host.len() <= 253
            && host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        ensure!(
            dns_name || host.parse::<IpAddr>().is_ok(),
            "invalid SSH host"
        );
        ensure!(self.port != 0, "invalid SSH port");
        ensure!(
            (1..=64).contains(&self.user.len())
                && !self.user.starts_with('-')
                && self
                    .user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "invalid SSH user"
        );
        ensure!(
            self.identity_file != self.known_hosts,
            "separate SSH key and host pins required"
        );
        for path in [&self.worker_path, &self.config_path].into_iter().flatten() {
            ensure!(
                remote_file_path(path),
                "invalid remote SSH worker or config path"
            );
        }
        check_file(&self.identity_file, true)?;
        check_file(&self.known_hosts, false)
    }

    fn command(&self) -> Result<Command> {
        self.validate()?;
        let worker = self
            .worker_path
            .as_deref()
            .unwrap_or(Path::new("airstrike-worker"));
        let remote = match &self.config_path {
            Some(config) => format!("{} --config {} serve", worker.display(), config.display()),
            None => format!("{} serve", worker.display()),
        };
        let mut command = Command::new("/usr/bin/ssh");
        command.env_clear().args(["-F", "none", "-T", "-x"]);
        for option in [
            "BatchMode=yes",
            "PreferredAuthentications=publickey",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
            "StrictHostKeyChecking=yes",
            "GlobalKnownHostsFile=/dev/null",
            "UpdateHostKeys=no",
            "VerifyHostKeyDNS=no",
            "CheckHostIP=no",
            "ConnectionAttempts=1",
            "ConnectTimeout=10",
            "ServerAliveInterval=5",
            "ServerAliveCountMax=2",
        ] {
            command.args(["-o", option]);
        }
        command
            .arg("-o")
            .arg(format!("UserKnownHostsFile={}", self.known_hosts.display()))
            // A missing -i file can be skipped by OpenSSH before default keys
            // are resolved. Keep the explicit identity even during rotation.
            .arg("-o")
            .arg(format!("IdentityFile={}", self.identity_file.display()))
            .arg("-p")
            .arg(self.port.to_string())
            .arg("-l")
            .arg(&self.user)
            .arg("--")
            .arg(&self.host)
            .arg(remote);
        Ok(command)
    }
}

// The remote login shell parses OpenSSH's command string. Permit a single
// absolute POSIX filename per option, with no expansion or traversal syntax.
fn remote_file_path(path: &Path) -> bool {
    path.to_str()
        .and_then(|p| p.strip_prefix('/'))
        .is_some_and(|p| {
            p.split('/').all(|part| {
                !matches!(part, "" | "." | "..")
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        })
}

fn check_file(path: &Path, private: bool) -> Result<()> {
    // OpenSSH expands tokens, variables and whitespace inside path options.
    ensure!(
        path.is_absolute()
            && path.to_str().is_some_and(|p| {
                p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            }),
        "invalid SSH credential path"
    );
    let metadata = path
        .metadata()
        .map_err(|_| anyhow::anyhow!("missing SSH credential file"))?;
    ensure!(metadata.is_file(), "expected a regular SSH credential file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let forbidden = if private { 0o077 } else { 0o022 };
        ensure!(
            metadata.permissions().mode() & forbidden == 0,
            "unsafe SSH credential permissions"
        );
    }
    Ok(())
}

pub(crate) async fn probe(config: &SshConfig) -> Result<Probe> {
    match call(
        config.command()?,
        Request::Probe {},
        TRANSPORT_GRACE,
        CancellationToken::new(),
        None,
    )
    .await?
    {
        Response::Probe { probe } => Ok(probe),
        _ => anyhow::bail!("unexpected SSH probe response"),
    }
}

pub(crate) async fn invoke(
    config: &SshConfig,
    identity: &str,
    req: &Invocation,
    cancel: CancellationToken,
    logs: Option<Sender<WorkerLog>>,
) -> Outcome {
    let Ok(command) = config.command() else {
        return Outcome::blocked("invalid SSH profile or credential files");
    };
    if identity.is_empty() {
        return Outcome::blocked("missing remote worker identity");
    }
    let request = Request::Invoke {
        identity: identity.into(),
        invocation: req.clone(),
    };
    let deadline = Duration::from_millis(req.timeout_ms) + TRANSPORT_GRACE;
    invocation_outcome(call(command, request, deadline, cancel, logs).await)
}

/// Lookup never dispatches the effect, even if the journal has no record.
pub(crate) async fn receipt(config: &SshConfig, identity: &str, req: &Invocation) -> Outcome {
    let Ok(command) = config.command() else {
        return Outcome::uncertain("cannot verify receipt with this SSH profile");
    };
    let request = Request::Receipt {
        identity: identity.into(),
        invocation: req.clone(),
    };
    match call(
        command,
        request,
        TRANSPORT_GRACE,
        CancellationToken::new(),
        None,
    )
    .await
    {
        Ok(Response::Outcome { outcome }) => outcome,
        _ => Outcome::uncertain("remote receipt unavailable"),
    }
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("SSH dispatch cancelled before launch")]
    Cancelled,
    #[error("{0}")]
    Blocked(&'static str),
    #[error("{0}")]
    Uncertain(&'static str),
}

fn invocation_outcome(reply: Result<Response, Failure>) -> Outcome {
    match reply {
        Ok(Response::Outcome { outcome }) => outcome,
        Ok(_) => Outcome::uncertain("unexpected SSH response"),
        Err(Failure::Cancelled) => Outcome::aborted("SSH dispatch cancelled before launch"),
        Err(Failure::Blocked(reason)) => Outcome::blocked(reason),
        Err(Failure::Uncertain(reason)) => Outcome::uncertain(reason),
    }
}

fn encode(request: &Request) -> Result<Vec<u8>, Failure> {
    use Failure::Blocked;
    let binary_bytes = match request {
        Request::Probe {} => 0,
        Request::Invoke { invocation, .. } | Request::Receipt { invocation, .. } => {
            crate::handoff::payload_bytes(invocation)
                .map_err(|_| Blocked("invalid SSH input files"))?
        }
    };
    let mut payload = serde_json::to_vec(request).map_err(|_| Blocked("invalid SSH request"))?;
    if payload.len() > MAX_REQUEST_WIRE_BYTES || payload.len() > MAX_REQUEST_BYTES + binary_bytes {
        return Err(Blocked("SSH request too large"));
    }
    payload.push(b'\n');
    Ok(payload)
}

async fn call(
    mut command: Command,
    request: Request,
    deadline: Duration,
    cancel: CancellationToken,
    logs: Option<Sender<WorkerLog>>,
) -> Result<Response, Failure> {
    use Failure::{Blocked, Uncertain};
    let payload = encode(&request)?;
    let probing = matches!(request, Request::Probe {});
    drop(request);
    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Blocked("could not launch OpenSSH"))?;
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err("SSH cancelled during dispatch"),
        _ = tokio::time::sleep(deadline) => Err("SSH worker deadline expired"),
        result = exchange(&mut child, payload, probing, logs) => result,
    };
    if result.is_err() {
        #[cfg(unix)]
        if let Some(pid) = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .filter(|id| *id > 1)
        {
            // SAFETY: the unreaped child leads a process group created for this call alone.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = child.start_kill();
        // A stuck local SSH process cannot delay quarantine indefinitely.
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    }
    result.map_err(Uncertain)
}

// A single step may attach one phase file or screenshot. Its allowance
// cannot be spent on unbounded text or structured observations.
fn bounded_observation(outcome: &Outcome) -> bool {
    outcome.files.len() <= 1
        && outcome
            .files
            .iter()
            .all(|file| file.data.len() <= MAX_INPUT_BYTES)
        && outcome.stdout.len() <= MAX_TEXT
        && outcome.stderr.len() <= MAX_TEXT
        && outcome.message.len() <= MAX_TEXT
        && serde_json::to_vec(&outcome.data).is_ok_and(|data| data.len() <= MAX_REQUEST_BYTES)
}

async fn exchange(
    child: &mut Child,
    payload: Vec<u8>,
    probing: bool,
    logs: Option<Sender<WorkerLog>>,
) -> Result<Response, &'static str> {
    let mut input = child.stdin.take().ok_or("missing SSH input")?;
    input
        .write_all(&payload)
        .await
        .map_err(|_| "SSH delivery interrupted")?;
    drop(input);
    drop(payload);

    let mut output = BufReader::new(child.stdout.take().ok_or("missing SSH output")?);
    let mut remaining = MAX_WIRE_BYTES;
    let mut log_bytes = 0;
    let mut dropped = false;
    let mut terminal = None;
    loop {
        let mut line = Vec::new();
        let limit = remaining.min(MAX_RESPONSE_BYTES) + 1;
        let n = (&mut output)
            .take(limit as u64)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| "SSH reply interrupted")?;
        if n == 0 {
            break;
        }
        if terminal.is_some() || n > remaining || line.pop() != Some(b'\n') {
            return Err("trailing, oversized or incomplete SSH reply");
        }
        remaining -= n;
        let record = serde_json::from_slice(&line).map_err(|_| "malformed SSH reply")?;
        match record {
            Response::Log { log } if !probing => {
                log_bytes += n;
                if log_bytes > 4 * 1024 * 1024
                    || log.text.len() > MAX_FRAME
                    || !matches!(log.stream.as_str(), "stdout" | "stderr" | "status")
                {
                    return Err("invalid SSH log frame");
                }
                // A slow log subscriber must never prevent receipt collection.
                if let Some(sender) = &logs
                    && !dropped
                {
                    dropped = sender.try_send(log).is_err();
                }
            }
            Response::Probe { .. } if probing => terminal = Some(record),
            Response::Outcome { mut outcome } if !probing => {
                if !bounded_observation(&outcome) {
                    return Err("oversized SSH observation");
                }
                if dropped {
                    outcome.note_log_gap();
                }
                terminal = Some(Response::Outcome { outcome });
            }
            _ => return Err("unexpected SSH reply"),
        }
    }
    let status = child.wait().await.map_err(|_| "SSH status unavailable")?;
    if !status.success() {
        return Err("SSH session failed, verify host key, account and worker");
    }
    terminal.ok_or("SSH worker returned no receipt")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{OutcomeState, WorkerFile};
    use airstrike_model::Task;
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};
    use tempfile::NamedTempFile;
    use uuid::Uuid;

    fn request() -> Request {
        Request::Invoke {
            identity: "worker-1".into(),
            invocation: Invocation {
                target_id: Uuid::from_u128(1),
                attempt_id: Uuid::from_u128(2),
                step_id: "check".into(),
                inputs: vec![],
                task: Task::Echo {
                    text: "test\n$HOME".into(),
                    delay_ms: 0,
                },
                timeout_ms: 1000,
            },
        }
    }

    fn line(record: Response) -> String {
        serde_json::to_string(&record).unwrap() + "\n"
    }

    fn log_line() -> String {
        line(Response::Log {
            log: WorkerLog {
                stream: "stdout".into(),
                text: "running".into(),
            },
        })
    }

    // No network or SSH process. Check the exact single request and EOF before replying.
    fn fixture(request: &Request, reply: &str, status: i32) -> Command {
        let mut command = Command::new("/bin/sh");
        command.env_clear().args([
            "-c",
            r#"IFS= read -r line && test "$line" = "$1" || exit 1
               if IFS= read -r extra; then exit 2; fi
               printf '%s' "$2"
               printf 'private diagnostic' >&2
               exit "$3""#,
            "worker-fixture",
            &serde_json::to_string(request).unwrap(),
            reply,
            &status.to_string(),
        ]);
        command
    }

    #[test]
    fn remote_paths_are_optional_and_cannot_change_the_worker_arguments() {
        let key = NamedTempFile::new().unwrap();
        let pins = NamedTempFile::new().unwrap();
        let legacy = serde_json::json!({
            "host": "worker.example.org", "user": "runner", "port": 22,
            "identity_file": key.path(), "known_hosts": pins.path(),
        });
        let mut config: SshConfig = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(serde_json::to_value(&config).unwrap(), legacy);
        let check_command = |config: &SshConfig, expected: &str| {
            let command = config.command().unwrap();
            assert_eq!(command.as_std().get_args().last().unwrap(), expected);
        };
        config.config_path = Some("/srv/qa_1/config.json".into());
        check_command(
            &config,
            "airstrike-worker --config /srv/qa_1/config.json serve",
        );
        config.worker_path = Some("/srv/qa_1/bin/worker-cli".into());
        check_command(
            &config,
            "/srv/qa_1/bin/worker-cli --config /srv/qa_1/config.json serve",
        );
        config.config_path = None;
        check_command(&config, "/srv/qa_1/bin/worker-cli serve");

        for bad in [
            "",
            "bin/worker",
            "~/worker",
            "/",
            "//worker",
            "/bin/",
            "/bin//w",
            "/bin/../w",
            "/./w",
            "/bin/w -v",
            "/bin/w\n",
            "/bin/w;id",
            "/bin/$USER",
            "/bin/\u{fffd}",
            "/bin/*",
            "/bin/'w'",
            "/bin/w\0",
        ] {
            config.worker_path = Some(bad.into());
            assert!(config.command().is_err(), "worker path {bad:?}");
            config.config_path = config.worker_path.take();
            assert!(config.command().is_err(), "config path {bad:?}");
            config.config_path = None;
        }
    }

    #[test]
    fn only_the_operator_pin_and_key_are_used_for_a_fixed_command() {
        let key = NamedTempFile::new().unwrap();
        let pins = NamedTempFile::new().unwrap();
        let mut config = SshConfig {
            host: "worker.example.org".into(),
            port: 2222,
            user: "runner".into(),
            identity_file: key.path().to_owned(),
            known_hosts: pins.path().to_owned(),
            worker_path: None,
            config_path: None,
        };
        let command = config.command().unwrap();
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect();
        assert_eq!(command.as_std().get_program(), "/usr/bin/ssh");
        assert_eq!(&args[..4], ["-F", "none", "-T", "-x"]);
        for setting in [
            "BatchMode=yes",
            "IdentityAgent=none",
            "IdentitiesOnly=yes",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
            "StrictHostKeyChecking=yes",
            "GlobalKnownHostsFile=/dev/null",
            "UpdateHostKeys=no",
            &format!("UserKnownHostsFile={}", pins.path().display()),
        ] {
            assert!(args.contains(&setting));
        }
        assert_eq!(
            &args[args.len() - 9..],
            [
                "-o",
                &format!("IdentityFile={}", key.path().display()),
                "-p",
                "2222",
                "-l",
                "runner",
                "--",
                "worker.example.org",
                "airstrike-worker serve"
            ]
        );
        for bad in ["-V", "other@host", "a b", "worker\n", "worker:23", ""] {
            config.host = bad.into();
            assert!(config.command().is_err());
        }
        config.host = "2001:db8::1".into();
        config.validate().unwrap();
        config.known_hosts = "/keys/%h".into();
        assert!(config.command().is_err());
        config.known_hosts = pins.path().to_owned();
        key.as_file()
            .set_permissions(Permissions::from_mode(0o644))
            .unwrap();
        assert!(config.command().is_err());
    }

    #[tokio::test]
    async fn probe_sends_no_invocation_or_credentials() {
        assert!(serde_json::from_str::<Request>(r#"{"kind":"probe","extra":"field"}"#).is_err());
        assert_eq!(
            serde_json::to_string(&Request::Probe {}).unwrap(),
            r#"{"kind":"probe"}"#
        );
        let probe = Probe {
            identity: "worker-1".into(),
            os: "linux".into(),
            arch: "aarch64".into(),
            cpu_count: 8,
            commands: vec!["verify".into()],
            browser: false,
        };
        let command = fixture(
            &Request::Probe {},
            &line(Response::Probe {
                probe: probe.clone(),
            }),
            0,
        );
        let reply = call(
            command,
            Request::Probe {},
            TRANSPORT_GRACE,
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
        assert!(matches!(reply, Response::Probe { probe: observed } if observed == probe));
    }

    #[tokio::test]
    async fn receipt_lookup_is_distinct_from_dispatch_and_fails_closed() {
        let Request::Invoke {
            identity,
            invocation,
        } = request()
        else {
            unreachable!()
        };
        let lookup = Request::Receipt {
            identity: identity.clone(),
            invocation: invocation.clone(),
        };
        let payload = serde_json::to_value(&lookup).unwrap();
        assert_eq!(payload["kind"], "receipt");
        assert_eq!(
            payload["invocation"],
            serde_json::to_value(&invocation).unwrap()
        );
        let invalid = SshConfig {
            host: String::new(),
            port: 22,
            user: "runner".into(),
            identity_file: "/invalid/key".into(),
            known_hosts: "/invalid/pins".into(),
            worker_path: None,
            config_path: None,
        };
        assert_eq!(
            receipt(&invalid, &identity, &invocation).await.state,
            OutcomeState::Uncertain
        );
    }

    #[tokio::test]
    async fn slow_log_consumer_cannot_block_a_valid_negative_product_result() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let mut result = Outcome::completed();
        result.exit_code = Some(5);
        result.files.push(WorkerFile {
            name: "sample".into(),
            media_type: "application/octet-stream".into(),
            data: vec![0, 255],
        });
        let reply = log_line()
            + &log_line()
            + &line(Response::Outcome {
                outcome: result.clone(),
            });
        let command = fixture(&request(), &reply, 0);
        let actual = call(
            command,
            request(),
            Duration::from_secs(2),
            CancellationToken::new(),
            Some(tx),
        )
        .await;
        result.note_log_gap();
        assert_eq!(invocation_outcome(actual), result);
        assert_eq!(rx.recv().await.unwrap().text, "running");
        assert!(rx.recv().await.is_none());
    }

    #[tokio::test]
    async fn truncated_duplicate_and_lost_receipts_hold_the_host() {
        let done = line(Response::Outcome {
            outcome: Outcome::completed(),
        });
        for (reply, status) in [
            ("", 0),
            (&log_line(), 0),
            ("unknown\n", 0),
            (done.trim_end(), 0),
            (&(done.clone() + &done), 0),
            (&(done.clone() + &log_line()), 0),
            (&done, 255),
        ] {
            let command = fixture(&request(), reply, status);
            let result = invocation_outcome(
                call(
                    command,
                    request(),
                    Duration::from_secs(2),
                    CancellationToken::new(),
                    None,
                )
                .await,
            );
            assert_eq!(result.state, OutcomeState::Uncertain);
            assert!(!result.message.contains("private diagnostic"));
        }
    }

    #[test]
    fn a_remote_step_can_attach_only_one_file_of_at_most_eight_mib() {
        let mut outcome = Outcome::completed();
        let file = WorkerFile {
            name: "build.bin".into(),
            media_type: "application/octet-stream".into(),
            data: vec![0],
        };
        outcome.files = vec![file.clone(), file];
        assert!(!bounded_observation(&outcome));
        outcome.files.pop();
        outcome.files[0].data.resize(MAX_INPUT_BYTES + 1, 0);
        assert!(!bounded_observation(&outcome));
        outcome.files[0].data.pop();
        assert!(bounded_observation(&outcome));
    }

    #[tokio::test]
    async fn remote_logs_and_observations_must_obey_local_text_limits() {
        let done = line(Response::Outcome {
            outcome: Outcome::completed(),
        });
        for reply in [
            line(Response::Log {
                log: WorkerLog {
                    stream: "executor".into(),
                    text: "spoof".into(),
                },
            }) + &done,
            line(Response::Log {
                log: WorkerLog {
                    stream: "stdout".into(),
                    text: "x".repeat(MAX_FRAME + 1),
                },
            }) + &done,
            line(Response::Outcome {
                outcome: Outcome {
                    stdout: "x".repeat(MAX_TEXT + 1),
                    ..Outcome::completed()
                },
            }),
        ] {
            let command = fixture(&request(), &reply, 0);
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let reply = call(
                command,
                request(),
                TRANSPORT_GRACE,
                CancellationToken::new(),
                Some(tx),
            )
            .await;
            assert_eq!(invocation_outcome(reply).state, OutcomeState::Uncertain);
            assert!(rx.recv().await.is_none());
        }
    }

    #[tokio::test]
    async fn cancellation_before_launch_cannot_start_ssh() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let reply = call(
            Command::new("/missing"),
            request(),
            TRANSPORT_GRACE,
            cancel,
            None,
        )
        .await;
        assert_eq!(invocation_outcome(reply).state, OutcomeState::Aborted);
    }

    #[tokio::test]
    async fn cancel_and_timeout_during_dispatch_cannot_confirm_remote_cleanup() {
        for abort in [true, false] {
            let mut command = Command::new("/bin/sh");
            command.args([
                "-c",
                r#"IFS= read -r line; printf '%s' "$1"; exec /bin/sleep 10"#,
                "worker-fixture",
                &log_line(),
            ]);
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let cancel = CancellationToken::new();
            let deadline = if abort {
                Duration::from_secs(3)
            } else {
                Duration::from_millis(50)
            };
            let call = call(command, request(), deadline, cancel.clone(), Some(tx));
            let (reply, ()) = tokio::join!(call, async {
                if abort {
                    rx.recv().await.unwrap();
                    cancel.cancel();
                }
            });
            let result = invocation_outcome(reply);
            assert_eq!(result.state, OutcomeState::Uncertain);
            assert!(
                result
                    .message
                    .contains(if abort { "cancelled" } else { "deadline" })
            );
        }
    }

    #[tokio::test]
    async fn oversized_request_is_rejected_before_launch() {
        let mut oversized = request();
        if let Request::Invoke { identity, .. } = &mut oversized {
            *identity = "x".repeat(MAX_REQUEST_BYTES);
        }
        let result = call(
            Command::new("/missing"),
            oversized,
            TRANSPORT_GRACE,
            CancellationToken::new(),
            None,
        )
        .await;
        assert!(matches!(
            result,
            Err(Failure::Blocked("SSH request too large"))
        ));
    }

    #[test]
    fn only_phase_data_extends_the_dispatch_and_receipt_envelopes() {
        let Request::Invoke {
            identity,
            mut invocation,
        } = request()
        else {
            unreachable!()
        };
        invocation.task = Task::Command {
            command: "verify".into(),
        };
        invocation.inputs = ["build.bin", "fixture.bin"]
            .map(|name| WorkerFile {
                name: name.into(),
                media_type: "application/octet-stream".into(),
                data: vec![0; crate::MAX_INPUT_BYTES],
            })
            .into();
        let dispatch = Request::Invoke {
            identity,
            invocation,
        };
        let bytes = encode(&dispatch).unwrap().len();
        assert!(bytes > MAX_REQUEST_BYTES && bytes <= MAX_REQUEST_WIRE_BYTES + 1);
        let Request::Invoke {
            identity,
            invocation,
        } = dispatch
        else {
            unreachable!()
        };
        let mut lookup = Request::Receipt {
            identity,
            invocation,
        };
        assert_eq!(encode(&lookup).unwrap().len(), bytes + 1);
        let Request::Receipt { invocation, .. } = &mut lookup else {
            unreachable!()
        };
        invocation.inputs[0].data.push(0);
        assert!(matches!(
            encode(&lookup),
            Err(Failure::Blocked("invalid SSH input files"))
        ));
        if let Request::Receipt {
            identity,
            invocation,
        } = &mut lookup
        {
            invocation.inputs.truncate(1);
            invocation.inputs[0].data.truncate(1);
            *identity = "x".repeat(MAX_REQUEST_BYTES);
        }
        assert!(matches!(
            encode(&lookup),
            Err(Failure::Blocked("SSH request too large"))
        ));
    }
}
