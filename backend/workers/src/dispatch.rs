use std::{path::PathBuf, sync::Arc, time::Duration};

use airstrike_model::{Binding, Task};
use anyhow::{Result, ensure};
use tokio::{sync::mpsc, task::spawn_blocking, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::{
    Invocation, Outcome, OutcomeState, Probe, WorkerLog, WorkerProfile, browser,
    evidence::{Evidence, MAX_TEXT},
    handoff, http,
    journal::{Delivery, Journal},
    process, sandbox, ssh,
};

/// The server authorizes Target ownership and scheduling before dispatch.
/// Each worker independently applies the capabilities of its installed profile.
#[derive(Clone)]
pub struct Worker {
    profile: Arc<WorkerProfile>,
    journal: Journal,
}

impl Worker {
    pub fn new(profile: WorkerProfile, data_dir: PathBuf) -> Result<Self> {
        validate_profile(&profile)?;
        let journal = Journal::new(&data_dir, &profile.identity)?;
        Ok(Self {
            profile: Arc::new(profile),
            journal,
        })
    }

    pub fn profile(&self) -> &WorkerProfile {
        &self.profile
    }

    pub fn binding(&self, key: &str) -> Binding {
        self.profile.binding(key)
    }

    /// Check fully assembled dynamic inputs against the destination Host's
    /// text policy. A redaction marker is never usable as an input value.
    pub fn safe_inputs(&self, inputs: &[&str]) -> bool {
        Evidence::new(self.profile.redact.iter(), None)
            .is_ok_and(|policy| inputs.iter().all(|input| policy.safe_input(input)))
    }

    pub async fn probe(&self) -> Result<Probe> {
        let profile = self.profile();
        if let Some(config) = &profile.ssh {
            let mut probe = ssh::probe(config).await?;
            ensure!(
                probe.identity == profile.identity,
                "Remote worker identity mismatch"
            );
            ensure!(
                profile.platform.is_empty() || probe.os == profile.platform,
                "Remote worker platform mismatch"
            );
            ensure!(
                profile.architecture.is_empty() || probe.arch == profile.architecture,
                "Remote worker architecture mismatch"
            );
            probe
                .commands
                .retain(|name| profile.commands.contains_key(name));
            probe.browser &= profile.browser.is_some();
            return Ok(probe);
        }
        Ok(Probe {
            identity: profile.identity.clone(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            cpu_count: std::thread::available_parallelism()?.get() as u32,
            commands: profile
                .commands
                .iter()
                .filter(|(_, c)| {
                    process::executable(&c.executable) && (c.trusted || sandbox::available())
                })
                .map(|(key, _)| key.clone())
                .collect(),
            browser: profile.browser.as_ref().is_some_and(browser::available),
        })
    }

    /// Read only. A lost SSH reply can be reconciled without dispatching the
    /// operation again. Absence of a receipt never proves cleanup succeeded.
    pub async fn receipt(&self, req: &Invocation) -> Result<Option<Outcome>> {
        let mut request = req.clone();
        normalize(&mut request)?;
        let journal = self.journal.clone();
        let (request, known) =
            spawn_blocking(move || journal.lookup(&request).map(|known| (request, known)))
                .await??;
        if let Some(config) = &self.profile.ssh
            && known
                .as_ref()
                .is_none_or(|v| v.state == OutcomeState::Uncertain)
        {
            let evidence = self.evidence(&request.task, None)?;
            if !request.inputs.is_empty() {
                self.authorize(&request, &evidence)
                    .map_err(anyhow::Error::msg)?;
            }
            let mut remote = ssh::receipt(config, &self.profile.identity, &request).await;
            evidence.sanitize(&mut remote);
            handoff::review(&self.profile, &request, &evidence, &mut remote);
            return Ok(Some(remote));
        }
        known
            .map(|outcome| self.review_replay(&request, outcome))
            .transpose()
    }

    fn review_replay(&self, req: &Invocation, mut known: Outcome) -> Result<Outcome> {
        if matches!(req.task, Task::Command { .. }) {
            let evidence = self.evidence(&req.task, None)?;
            handoff::review(&self.profile, req, &evidence, &mut known);
        }
        Ok(known)
    }

    pub async fn invoke(
        &self,
        mut req: Invocation,
        cancel: CancellationToken,
        logs: Option<mpsc::Sender<WorkerLog>>,
    ) -> Outcome {
        if let Err(e) = normalize(&mut req) {
            return Outcome::blocked(&e.to_string());
        }
        let journal = self.journal.clone();
        // Move the input buffers through the journal thread. Two full-size
        // files would otherwise incur an extra 16 MiB copy per dispatch.
        let (req, claim) =
            match spawn_blocking(move || journal.begin(&req).map(|delivery| (req, delivery))).await
            {
                Ok(Ok((req, Delivery::Launch(claim)))) => (req, claim),
                Ok(Ok((req, Delivery::Known(outcome)))) => {
                    return self.review_replay(&req, outcome).unwrap_or_else(|_| {
                        Outcome::uncertain("Could not verify the stored worker evidence")
                    });
                }
                _ => return Outcome::uncertain("Could not verify dispatch journal"),
            };

        let start = Instant::now();
        let mut outcome = match self.evidence(&req.task, logs) {
            Err(_) => Outcome::blocked("Invalid worker evidence policy"),
            Ok(evidence) => {
                let mut result = if cancel.is_cancelled() {
                    Outcome::aborted("Cancelled before dispatch")
                } else if let Err(reason) = self.authorize(&req, &evidence) {
                    Outcome::blocked(reason)
                } else if let Some(config) = &self.profile.ssh {
                    self.remote(config, &req, cancel, &evidence).await
                } else {
                    self.local(&req, cancel, &evidence).await
                };
                evidence.sanitize(&mut result);
                handoff::review(&self.profile, &req, &evidence, &mut result);
                if self.profile.ssh.is_none() {
                    if matches!(req.task, Task::Echo { .. } | Task::Http { .. }) {
                        evidence.log("stdout", &result.stdout);
                    }
                    if let Some(code) = result.exit_code {
                        evidence.log("status", &format!("Exit code {code}"));
                    }
                }
                evidence.account_for_logs(&mut result);
                result
            }
        };
        if self.profile.ssh.is_none() {
            outcome.duration_ms = start.elapsed().as_millis() as u64;
        }
        match spawn_blocking(move || claim.complete(outcome)).await {
            Ok(Ok(result)) => result,
            _ => {
                Outcome::uncertain("Could not persist the final receipt. Reconcile before retrying")
            }
        }
    }

    fn evidence(&self, task: &Task, logs: Option<mpsc::Sender<WorkerLog>>) -> Result<Evidence> {
        let spec = match task {
            Task::Command { command } => self.profile.commands.get(command),
            _ => None,
        };
        Evidence::new(
            self.profile
                .redact
                .iter()
                .chain(spec.into_iter().flat_map(|spec| spec.env.values())),
            logs,
        )
    }

    fn authorize(&self, req: &Invocation, evidence: &Evidence) -> Result<(), &'static str> {
        let profile = self.profile();
        if req.timeout_ms > profile.max_timeout_ms {
            return Err("Step timeout exceeds the host grant");
        }
        match &req.task {
            Task::CommandMap { .. } => Err("Command routes must be resolved before dispatch"),
            Task::Agent { .. } => Err("Agent steps require the server's agent driver"),
            Task::Script { .. } if !profile.allow_scripts => {
                Err("Scripts are disabled on this host")
            }
            Task::Script { script } if script.trim().is_empty() || script.contains('\0') => {
                Err("Scripts require nonblank text without NUL bytes")
            }
            Task::Command { command } => {
                let spec = profile
                    .commands
                    .get(command)
                    .ok_or("Command is not enrolled on this host")?;
                handoff::authorize(req, spec, evidence)
            }
            Task::Browser { .. } if profile.browser.is_none() => {
                Err("Browser is disabled on this host")
            }
            Task::Browser { url, .. } | Task::Http { url, .. }
                if !http::allowed_url(profile, url) =>
            {
                Err("URL is invalid or outside the approved origins")
            }
            // The executing Host may know secrets absent from the server's
            // profile. Reject the entire journey before any browser action.
            Task::Browser { steps, .. }
                if steps.iter().any(|step| {
                    step["data_only"] == true
                        && (step["op"] != "fill"
                            || !step["value"]
                                .as_str()
                                .is_some_and(|v| evidence.safe_input(v)))
                }) =>
            {
                Err("Dynamic browser input denied by host policy")
            }
            Task::Echo { text, .. } | Task::Script { script: text } if text.len() > MAX_TEXT => {
                Err("Step payload exceeds 64 KiB")
            }
            _ => Ok(()),
        }
    }

    async fn remote(
        &self,
        config: &crate::SshConfig,
        req: &Invocation,
        cancel: CancellationToken,
        evidence: &Evidence,
    ) -> Outcome {
        // Apply coordinator-side redaction even when the remote worker uses
        // different secret literals. Do not forward arbitrary stream names.
        let (sender, mut receiver) = mpsc::channel(32);
        let transport = ssh::invoke(config, &self.profile.identity, req, cancel, Some(sender));
        let relay = async {
            let mut stdout = evidence.live("stdout");
            let mut stderr = evidence.live("stderr");
            let mut status = evidence.live("status");
            while let Some(log) = receiver.recv().await {
                match log.stream.as_str() {
                    "stdout" => stdout.push(&log.text),
                    "stderr" => stderr.push(&log.text),
                    "status" => status.push(&log.text),
                    _ => {}
                }
            }
            [stdout, stderr, status]
        };
        let (outcome, streams) = tokio::join!(transport, relay);
        if outcome.state != OutcomeState::Uncertain && !outcome.has_log_gap() {
            for stream in streams {
                stream.finish();
            }
        }
        outcome
    }

    async fn local(
        &self,
        req: &Invocation,
        cancel: CancellationToken,
        evidence: &Evidence,
    ) -> Outcome {
        let timeout = Duration::from_millis(req.timeout_ms);
        match &req.task {
            Task::Echo { text, delay_ms } => tokio::select! {
                biased;
                _ = cancel.cancelled() => Outcome::aborted("Echo cancelled"),
                _ = tokio::time::sleep(timeout) => Outcome::error("Echo timed out"),
                _ = tokio::time::sleep(Duration::from_millis((*delay_ms).into())) => {
                    Outcome { stdout: text.clone(), exit_code: Some(0), ..Outcome::completed() }
                }
            },
            Task::Http { method, .. } => {
                let read = matches!(
                    method.to_ascii_uppercase().as_str(),
                    "" | "HEAD" | "GET" | "OPTIONS"
                );
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => if read {
                        Outcome::aborted("HTTP request cancelled")
                    } else {
                        Outcome::uncertain("HTTP write cancelled. Verify effects before retrying")
                    },
                    _ = tokio::time::sleep(timeout) => if read {
                        Outcome::error("HTTP request timed out")
                    } else {
                        Outcome::uncertain("HTTP write timed out. Verify effects before retrying")
                    },
                    outcome = http::execute(&self.profile, &req.task) => outcome,
                }
            }
            Task::Command { .. } | Task::Script { .. } => {
                process::execute(&self.profile, req, cancel, evidence).await
            }
            Task::Browser { .. } => browser::execute(&self.profile, req, cancel, evidence).await,
            Task::Agent { .. } => Outcome::blocked("Agent steps require the server agent driver"),
            Task::CommandMap { .. } => {
                Outcome::blocked("Command routes must be resolved before dispatch")
            }
        }
    }
}

fn key(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn normalize(req: &mut Invocation) -> Result<()> {
    ensure!(
        !req.attempt_id.is_nil()
            && !req.target_id.is_nil()
            && (key(&req.step_id) || matches!(req.step_id.as_str(), "_build" | "_fixture")),
        "Invalid invocation identity"
    );
    if req.timeout_ms == 0 {
        req.timeout_ms = 30_000;
    }
    ensure!(req.timeout_ms <= 86_400_000, "Step timeout exceeds one day");
    handoff::payload_bytes(req)?;
    if let Task::Command { command } = &req.task {
        // Command metadata consists only of IDs, two keys, a deadline and
        // fixed file descriptors. Avoid base64 encoding the data here. The
        // journal digest and the SSH envelope each encode it independently.
        ensure!(key(command), "Invalid command name");
    } else {
        ensure!(
            serde_json::to_vec(req)?.len() <= ssh::MAX_REQUEST_BYTES,
            "Worker request metadata exceeds 1 MiB"
        );
    }
    Ok(())
}

fn validate_profile(profile: &WorkerProfile) -> Result<()> {
    ensure!(
        !profile.identity.is_empty()
            && profile.identity == profile.identity.trim()
            && profile.identity.len() <= 256
            && !profile.identity.contains(char::is_control),
        "A stable worker identity is required"
    );
    ensure!(
        (1..=86_400_000).contains(&profile.max_timeout_ms),
        "Worker timeout must be between 1 ms and one day"
    );
    if let Some(config) = &profile.ssh {
        config.validate()?;
    }
    for origin in &profile.allowed_origins {
        http::validate_origin(origin)?;
    }
    for (name, command) in &profile.commands {
        ensure!(key(name), "Invalid worker command name");
        handoff::validate(command)?;
        if profile.ssh.is_none() {
            ensure!(
                command.executable.is_absolute(),
                "Command executable must be absolute"
            );
        }
        ensure!(
            command.env.iter().all(|(name, value)| {
                !name.is_empty() && !name.contains(['=', '\0']) && !value.contains('\0')
            }) && command.args.iter().all(|arg| !arg.contains('\0')),
            "Invalid command argument or environment"
        );
    }
    if let Some(browser) = &profile.browser
        && profile.ssh.is_none()
    {
        ensure!(
            browser.node.is_absolute()
                && browser.executable.is_absolute()
                && browser.chromium.is_absolute()
                && browser.upload_dir.as_ref().is_none_or(|d| d.is_absolute()),
            "Browser executable and fixture paths must be absolute"
        );
    }
    Evidence::new(profile.redact.iter(), None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn request() -> Invocation {
        Invocation {
            target_id: Uuid::new_v4(),
            attempt_id: Uuid::new_v4(),
            step_id: "_build".into(),
            inputs: vec![],
            task: Task::Echo {
                text: "message hidden".into(),
                delay_ms: 0,
            },
            timeout_ms: 0,
        }
    }

    fn profile() -> WorkerProfile {
        WorkerProfile {
            identity: "host".into(),
            redact: vec!["hidden".into()],
            ..WorkerProfile::default()
        }
    }

    #[tokio::test]
    async fn reject_a_command_map_that_was_not_resolved_by_the_planner() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        let mut req = request();
        req.task = Task::CommandMap { routes: vec![] };
        let result = worker.invoke(req, CancellationToken::new(), None).await;
        assert_eq!(result.state, OutcomeState::Blocked);
        assert!(result.stdout.is_empty() && result.exit_code.is_none());
    }

    #[tokio::test]
    async fn probes_defaults_and_recovers_a_redacted_receipt_without_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        let probe = worker.probe().await.unwrap();
        let binding = worker.binding("example");
        assert_eq!(probe.os, binding.platform);
        assert_eq!(probe.arch, binding.architecture);
        assert!(probe.commands.is_empty() && !probe.browser);
        let req = request();
        assert!(worker.receipt(&req).await.unwrap().is_none());
        let (tx, mut rx) = mpsc::channel(4);
        let result = worker
            .invoke(req.clone(), CancellationToken::new(), Some(tx))
            .await;
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.stdout, "message [redacted]");
        assert_eq!(rx.recv().await.unwrap().text, result.stdout);
        let status = rx.recv().await.unwrap();
        assert_eq!(status.stream, "status");
        assert_eq!(status.text, "Exit code 0");
        assert!(rx.recv().await.is_none());
        let restarted = Worker::new(profile(), dir.path().into()).unwrap();
        assert_eq!(restarted.receipt(&req).await.unwrap(), Some(result.clone()));
        let mut changed = req.clone();
        changed.timeout_ms = 30_000;
        assert_eq!(
            restarted
                .invoke(changed.clone(), CancellationToken::new(), None)
                .await,
            result
        );
        changed.task = Task::default();
        assert_eq!(
            restarted
                .invoke(changed, CancellationToken::new(), None)
                .await
                .state,
            OutcomeState::Blocked
        );
    }

    #[tokio::test]
    async fn cancellation_and_timeout_are_not_product_results() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        let mut req = request();
        req.step_id = "_fixture".into();
        req.task = Task::Echo {
            text: "must not appear".into(),
            delay_ms: 10_000,
        };
        req.timeout_ms = 5;
        let result = worker
            .invoke(req.clone(), CancellationToken::new(), None)
            .await;
        assert_eq!(result.state, OutcomeState::Error);
        assert!(result.stdout.is_empty() && result.exit_code.is_none());
        let cancel = CancellationToken::new();
        cancel.cancel();
        req.attempt_id = Uuid::new_v4();
        let result = worker.invoke(req.clone(), cancel, None).await;
        assert_eq!(result.state, OutcomeState::Aborted);
        assert_eq!(worker.receipt(&req).await.unwrap(), Some(result));
    }

    #[tokio::test]
    async fn denies_ungranted_operations_and_untrusted_origins() {
        let dir = tempfile::tempdir().unwrap();
        for origin in [
            "http://user:password@example.com",
            "https://example.com/path",
        ] {
            let mut profile = profile();
            profile.allowed_origins.push(origin.into());
            assert!(Worker::new(profile, dir.path().into()).is_err());
        }
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        for task in [
            Task::Http {
                url: "https://example.com".into(),
                method: String::new(),
                body: String::new(),
            },
            Task::Command {
                command: "test".into(),
            },
            Task::Script {
                script: "exit 0".into(),
            },
            Task::Browser {
                url: "https://example.com".into(),
                steps: vec![],
                screenshot: false,
            },
            Task::Agent {
                agent: "agent".into(),
                goal: String::new(),
                rationale: String::new(),
            },
            Task::Echo {
                text: "a".repeat(MAX_TEXT + 1),
                delay_ms: 0,
            },
        ] {
            let result = worker
                .invoke(
                    Invocation { task, ..request() },
                    CancellationToken::new(),
                    None,
                )
                .await;
            assert_eq!(result.state, OutcomeState::Blocked);
            assert!(result.stdout.is_empty() && result.exit_code.is_none());
        }
    }

    #[test]
    fn identity_aliases_cannot_vary_by_surrounding_whitespace() {
        let dir = tempfile::tempdir().unwrap();
        for identity in ["", "host ", " host", "host\n"] {
            let mut profile = profile();
            profile.identity = identity.into();
            assert!(Worker::new(profile, dir.path().into()).is_err());
        }
    }

    #[test]
    fn dynamic_input_is_checked_after_assembly() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        assert!(worker.safe_inputs(&["Ready", "two lines\nare fine"]));
        for value in [
            "hidden",
            "[ReDaCtEd]",
            "Authorization: Bearer value",
            r#"{"api_key":"value"}"#,
        ] {
            assert!(!worker.safe_inputs(&["Ready", value]));
        }
    }

    #[test]
    fn validating_full_size_commands_preserves_input_buffers_and_bounds_keys() {
        let mut req = request();
        req.step_id = "compare".into();
        req.task = Task::Command {
            command: "compare".into(),
        };
        req.inputs = ["build.bin", "fixture.bin"]
            .map(|name| crate::WorkerFile {
                name: name.into(),
                media_type: "application/octet-stream".into(),
                data: vec![0; crate::MAX_INPUT_BYTES],
            })
            .into();
        let addresses: Vec<_> = req.inputs.iter().map(|file| file.data.as_ptr()).collect();
        normalize(&mut req).unwrap();
        assert!(
            req.inputs
                .iter()
                .map(|file| file.data.as_ptr())
                .eq(addresses)
        );
        req.task = Task::Command {
            command: "a".repeat(65),
        };
        assert!(normalize(&mut req).is_err());
    }

    #[tokio::test]
    async fn executing_host_checks_dynamic_fills_before_browser_launch() {
        let dir = tempfile::tempdir().unwrap();
        let profile = WorkerProfile {
            allowed_origins: vec!["https://example.com".into()],
            browser: Some(crate::BrowserConfig {
                node: dir.path().join("node"),
                executable: dir.path().join("adapter"),
                ..Default::default()
            }),
            ..profile()
        };
        let worker = Worker::new(profile, dir.path().into()).unwrap();
        let browser = |value: &str| Invocation {
            task: Task::Browser {
                url: "https://example.com/".into(),
                steps: vec![
                    serde_json::json!({"op":"fill","selector":"#title","value":"hidden"}),
                    serde_json::json!({"op":"fill","selector":"#body","value":value,"data_only":true}),
                ],
                screenshot: false,
            },
            ..request()
        };
        let safe = browser("test");
        let policy = worker.evidence(&safe.task, None).unwrap();
        assert!(worker.authorize(&safe, &policy).is_ok());
        for value in ["text containing hidden", "[Redacted]", "Bearer sample"] {
            let result = worker
                .invoke(browser(value), CancellationToken::new(), None)
                .await;
            assert_eq!(result.state, OutcomeState::Blocked);
            assert_eq!(
                result.message,
                "Dynamic browser input denied by host policy"
            );
            assert!(result.exit_code.is_none() && result.stdout.is_empty());
        }
    }

    #[tokio::test]
    async fn probe_excludes_files_without_execute_permission() {
        let dir = tempfile::tempdir().unwrap();
        let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        let mut profile = profile();
        profile.commands.insert(
            "check".into(),
            crate::CommandSpec {
                executable: file.path().into(),
                trusted: true,
                ..Default::default()
            },
        );
        profile.browser = Some(crate::BrowserConfig {
            executable: file.path().into(),
            node: file.path().into(),
            chromium: file.path().into(),
            ..Default::default()
        });
        let worker = Worker::new(profile, dir.path().into()).unwrap();
        let probe = worker.probe().await.unwrap();
        assert!(probe.commands.is_empty() && !probe.browser);
    }

    #[tokio::test]
    async fn malformed_shell_input_cannot_become_a_successful_noop() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(
            WorkerProfile {
                allow_scripts: true,
                ..profile()
            },
            dir.path().into(),
        )
        .unwrap();
        for script in [" \n", "exit 0\0exit 1"] {
            let mut req = request();
            req.task = Task::Script {
                script: script.into(),
            };
            let result = worker.invoke(req, CancellationToken::new(), None).await;
            assert_eq!(result.state, OutcomeState::Blocked);
            assert!(result.message.contains("nonblank"));
            assert!(result.exit_code.is_none());
        }
    }

    #[tokio::test]
    async fn the_durable_receipt_marks_live_gaps_without_corrupting_stdout() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(profile(), dir.path().into()).unwrap();
        let mut req = request();
        let expected = "a".repeat(MAX_TEXT);
        req.task = Task::Echo {
            text: expected.clone(),
            delay_ms: 0,
        };
        let (tx, _slow_client) = mpsc::channel(1);
        let result = worker
            .invoke(req.clone(), CancellationToken::new(), Some(tx))
            .await;
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.stdout, expected);
        assert!(result.message.contains("Live log incomplete"));
        assert_eq!(Some(result), worker.receipt(&req).await.unwrap());
    }
}
