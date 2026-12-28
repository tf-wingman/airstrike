//! Per-step process supervision. The child gets a private directory, a fresh
//! environment and separate bounded pipes. No Target value becomes host argv.

use std::{io, path::Path, process::Stdio, time::Duration};

use airstrike_model::Task;
use tempfile::TempDir;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Invocation, Outcome, OutcomeState, WorkerProfile,
    evidence::{Evidence, MAX_TEXT},
    handoff, sandbox,
};

pub(crate) fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_absolute()
            && path
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

pub(crate) fn workspace() -> io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("as-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir()
}

pub(crate) fn isolated(executable: &Path, dir: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", dir)
        .env("TMPDIR", dir);
    command
}

pub(crate) fn cleanup(work: TempDir, mut result: Outcome) -> Outcome {
    if work.close().is_err() {
        result.state = OutcomeState::Uncertain;
        result.message = "Could not remove the private workspace. Reconcile this host".into();
    }
    result
}

pub(crate) async fn execute(
    profile: &WorkerProfile,
    req: &Invocation,
    cancel: CancellationToken,
    evidence: &Evidence,
) -> Outcome {
    let (spec, input) = match &req.task {
        Task::Command { command } => {
            let Some(spec) = profile.commands.get(command) else {
                return Outcome::blocked("Command is not enrolled");
            };
            (Some(spec), &[][..])
        }
        Task::Script { script } if profile.allow_scripts => (None, script.as_bytes()),
        _ => return Outcome::blocked("Missing process grant"),
    };
    let Ok(work) = workspace() else {
        return Outcome::error("Could not create the private workspace");
    };
    if handoff::stage(work.path(), &req.inputs).await.is_err() {
        return cleanup(work, Outcome::error("Failed to stage command inputs"));
    }
    let publisher = if spec.is_some_and(|command| command.publish) {
        match handoff::Publisher::create(work.path(), &req.step_id).await {
            Ok(slot) => Some(slot),
            Err(_) => return cleanup(work, Outcome::error("Failed to create publication slot")),
        }
    } else {
        None
    };
    let (command, sandbox): (Command, Option<sandbox::Sandbox>) =
        if let Some(spec) = spec.filter(|spec| spec.trusted) {
            let mut command = isolated(&spec.executable, work.path());
            command.args(&spec.args).envs(&spec.env);
            (command, None)
        } else {
            let preparation = if req.inputs.is_empty() && publisher.is_none() {
                sandbox::prepare(spec, req.timeout_ms)
            } else {
                sandbox::prepare_files(spec, req.timeout_ms, work.path())
            };
            let Ok((command, sandbox)) = preparation else {
                return cleanup(
                    work,
                    Outcome::blocked("Sandbox or enrolled executable unavailable"),
                );
            };
            (command, Some(sandbox))
        };
    let mut result = run(
        command,
        input,
        work.path(),
        req.timeout_ms,
        cancel,
        evidence,
    )
    .await;
    if let Some(sandbox) = sandbox
        && result.state == OutcomeState::Completed
        && !result.exit_code.is_some_and(|code| sandbox.verify(code))
    {
        result = Outcome::error("Sandbox did not confirm startup and exit");
    }
    if let Some(slot) = publisher
        && result.state == OutcomeState::Completed
        && result.exit_code == Some(0)
    {
        match slot.collect(work.path()).await {
            Ok(file) => result.files.push(file),
            Err(_) => {
                result.state = OutcomeState::Error;
                result.message = "Expected a private output.bin of 1 byte to 8 MiB".into();
            }
        }
    }
    cleanup(work, result)
}

#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    complete: usize,
}

impl Capture {
    async fn collect(
        &mut self,
        mut pipe: impl AsyncRead + Unpin,
        stream: &'static str,
        evidence: &Evidence,
    ) -> Result<(), &'static str> {
        let mut live = evidence.live(stream);
        let mut buf = [0; 4096];
        loop {
            let count = pipe
                .read(&mut buf)
                .await
                .map_err(|_| "Failed to read child output")?;
            if self.bytes.len() + count > MAX_TEXT {
                return Err("Output exceeded 64 KiB");
            }
            let start = self.bytes.len();
            self.bytes.extend_from_slice(&buf[..count]);
            // Hold an unfinished line across reads. A token split at the pipe
            // boundary must be redacted as one value before live delivery.
            let through = if count == 0 {
                self.bytes.len()
            } else if let Some(index) = buf[..count].iter().rposition(|b| *b == b'\n') {
                start + index + 1
            } else {
                continue;
            };
            let text = std::str::from_utf8(&self.bytes[self.complete..through])
                .map_err(|_| "Expected UTF-8 child output")?;
            live.push(text);
            self.complete = through;
            if count == 0 {
                live.finish();
                return Ok(());
            }
        }
    }

    fn finish(mut self) -> String {
        self.bytes.truncate(self.complete);
        String::from_utf8(self.bytes).expect("only validated UTF-8 lines can be released")
    }
}

#[cfg(unix)]
mod group {
    use std::{io, process::ExitStatus, time::Duration};
    use tokio::{
        process::Child,
        time::{sleep, timeout},
    };

    pub(super) struct Group(pub Child);

    impl Group {
        fn pid(&self) -> io::Result<libc::pid_t> {
            self.0
                .id()
                .and_then(|id| id.try_into().ok())
                .filter(|id| *id > 1)
                .ok_or_else(|| io::Error::other("Child unavailable"))
        }

        // Keep the group leader waitable until after the last signal. Reaping
        // it first would allow PID reuse and risk signalling unrelated work.
        fn exited(&self) -> io::Result<bool> {
            let pid = self.pid()?;
            // SAFETY: waitid writes siginfo for our direct child. WNOWAIT
            // leaves it unreaped and si_pid is checked only on success.
            unsafe {
                let mut info: libc::siginfo_t = std::mem::zeroed();
                let status = libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                );
                if status != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(info.si_pid() == pid)
            }
        }

        pub(super) async fn ready(&self) -> io::Result<()> {
            while !self.exited()? {
                sleep(Duration::from_millis(5)).await;
            }
            Ok(())
        }

        fn signal(&self, signal: i32) -> io::Result<()> {
            self.exited()?;
            let pid = self.pid()?;
            // SAFETY: an unreaped child leads this dedicated process group.
            if unsafe { libc::kill(-pid, signal) } != 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::ESRCH) {
                    return Err(err);
                }
            }
            Ok(())
        }

        pub(super) async fn finish(&mut self, interrupted: bool) -> io::Result<ExitStatus> {
            if interrupted && !self.exited()? {
                self.signal(libc::SIGTERM)?;
                let _ = timeout(Duration::from_millis(800), self.ready()).await;
            }
            // Stop any remaining members even if the main program succeeded.
            self.signal(libc::SIGKILL)?;
            timeout(Duration::from_secs(2), self.0.wait()).await?
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            // If the executor itself is interrupted while awaiting this future,
            // the intent remains without a receipt and recovery holds the host.
            if self.0.id().is_some() {
                let _ = self.signal(libc::SIGKILL);
            }
        }
    }
}

#[cfg(unix)]
pub(crate) async fn run(
    mut command: Command,
    input: &[u8],
    work: &Path,
    timeout_ms: u64,
    cancel: CancellationToken,
    evidence: &Evidence,
) -> Outcome {
    if cancel.is_cancelled() {
        return Outcome::aborted("Cancelled before process startup");
    }
    let deadline = tokio::time::sleep(Duration::from_millis(timeout_ms));
    let Ok(child) = command
        .process_group(0)
        .kill_on_drop(true)
        .current_dir(work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return Outcome::blocked("Could not launch the enrolled executable");
    };
    let mut child = group::Group(child);
    let mut stdin = child.0.stdin.take().unwrap();
    let stdout = child.0.stdout.take().unwrap();
    let stderr = child.0.stderr.take().unwrap();
    let mut out = Capture::default();
    let mut err = Capture::default();

    let mut result = {
        let mut streams = std::pin::pin!(async {
            tokio::try_join!(
                async move {
                    stdin
                        .write_all(input)
                        .await
                        .map_err(|_| "Could not deliver step input")?;
                    drop(stdin);
                    Ok(())
                },
                out.collect(stdout, "stdout", evidence),
                err.collect(stderr, "stderr", evidence),
            )
        });
        let mut drained = false;
        let mut deadline = std::pin::pin!(deadline);
        let mut result = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break Outcome::aborted("Process cancelled"),
                _ = &mut deadline => break Outcome::error("Process timed out"),
                status = &mut streams, if !drained => {
                    drained = true;
                    if let Err(message) = status { break Outcome::error(message); }
                }
                state = child.ready() => break match state {
                    Ok(()) => Outcome::completed(),
                    Err(_) => Outcome::uncertain("Could not verify process ownership"),
                },
            }
        };
        match child.finish(result.state != OutcomeState::Completed).await {
            Err(_) => result = Outcome::uncertain("Could not verify process termination"),
            Ok(status) if result.state == OutcomeState::Completed => {
                if let Some(code) = status.code() {
                    result.exit_code = Some(code);
                } else {
                    result = Outcome::error("Process terminated by a signal");
                }
            }
            Ok(_) => {}
        }
        if !drained {
            match timeout(Duration::from_secs(1), streams).await {
                Err(_) => result = Outcome::uncertain("Descendant still holds process pipes"),
                Ok(Err(message)) if result.state == OutcomeState::Completed => {
                    result = Outcome::error(message)
                }
                _ => {}
            }
        }
        result
    };
    result.stdout = out.finish();
    result.stderr = err.finish();
    result
}

#[cfg(not(unix))]
pub(crate) async fn run(
    _: Command,
    _: &[u8],
    _: &Path,
    _: u64,
    _: CancellationToken,
    _: &Evidence,
) -> Outcome {
    Outcome::blocked("Process containment requires a Unix worker")
}
