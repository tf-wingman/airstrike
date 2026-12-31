use crate::{
    AuthorizedRemote,
    protocol::{self, MAX_REPLY, Reply, START},
};
use airstrike_sandbox::{Invocation, Outcome, decode_screenshot, is_screenshot, scrub};
use anyhow::{Context, Result, bail, ensure};
use std::{env, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufWriter},
    process::Command,
    sync::watch,
    time::{sleep, timeout},
};

const GRACE: Duration = Duration::from_secs(5);

fn ssh(remote: &AuthorizedRemote) -> Command {
    let mut cmd = Command::new("/usr/bin/ssh");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir("/")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args([
            "-T",
            "-S",
            "none",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oUpdateHostKeys=no",
            "-oClearAllForwardings=yes",
            "-oForwardAgent=no",
            "-oForwardX11=no",
            "-oPermitLocalCommand=no",
            "-oConnectTimeout=12",
            "-oServerAliveInterval=5",
            "-oServerAliveCountMax=2",
            "--",
            &remote.alias,
            if remote.user_install {
                ".local/share/airstrike/bin/airstrike-worker"
            } else {
                "airstrike-worker"
            },
        ]);
    for name in ["HOME", "USER", "LOGNAME", "SSH_AUTH_SOCK"] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd
}

/// Send one authorized invocation to a fixed worker command. Source, tests and
/// optional package must be private, frozen and scoped for this target. Both
/// collection and execution use the same protocol and host-side sandbox.
pub async fn run(
    remote: &AuthorizedRemote,
    invocation: &Invocation,
    cancel: watch::Receiver<bool>,
) -> Result<Outcome> {
    protocol::validate(invocation)?;
    if *cancel.borrow() || cancel.has_changed().is_err() {
        return Ok(Outcome {
            cancelled: true,
            ..Outcome::default()
        });
    }
    let mut child = ssh(remote).spawn().context("cannot start SSH transport")?;
    let reader = child.stdout.take().context("missing SSH stdout")?;
    let writer = child.stdin.take().context("missing SSH stdin")?;
    let outcome = exchange(reader, writer, invocation, cancel).await;
    if timeout(GRACE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    outcome
}

// A stopped upload cannot start the product. After START, preserve a worker
// reply if possible. If it is lost, never infer a successful cleanup.
async fn exchange(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    invocation: &Invocation,
    mut cancel: watch::Receiver<bool>,
) -> Result<Outcome> {
    let interrupt = async {
        tokio::select! {
            _ = cancel.wait_for(|stop| *stop) => true,
            _ = sleep(invocation.timeout) => false,
        }
    };
    tokio::pin!(interrupt);
    {
        let mut writer = BufWriter::new(&mut to);
        tokio::select! {
            biased;
            cancelled = &mut interrupt => return Ok(Outcome {
                cancelled, timed_out: !cancelled, ..Outcome::default()
            }),
            result = protocol::upload(&mut from, &mut writer, invocation) => result?,
        }
    }
    to.write_u8(START).await?;
    to.flush().await?;
    let result = protocol::read_json::<Reply>(&mut from, MAX_REPLY);
    tokio::pin!(result);
    let (reply, stopped) = tokio::select! {
        reply = &mut result => (reply.ok(), None),
        cancelled = &mut interrupt => {
            // EOF tells the worker to stop, reap the runner and report cleanup.
            drop(to);
            (timeout(GRACE, result).await.ok().and_then(Result::ok), Some(cancelled))
        }
    };
    let mut out = match reply {
        Some(Reply::Blocked) => bail!(
            "remote worker refused the assignment. Check the native runner and Linux isolation"
        ),
        Some(Reply::Finished(out)) => out,
        None => Outcome {
            issues: vec!["Remote worker disconnected after dispatch".into()],
            cleanup_error: Some("Cannot verify remote process and workspace cleanup".into()),
            ..Outcome::default()
        },
    };
    if let Some(cancelled) = stopped {
        out.cancelled = cancelled;
        out.timed_out = !cancelled;
    }
    ensure!(
        out.files
            .keys()
            .all(|name| invocation.outputs.contains(name)),
        "unexpected remote result file"
    );
    sanitize(invocation, &mut out);
    Ok(out)
}

fn sanitize(invocation: &Invocation, out: &mut Outcome) {
    // Text replacement would corrupt base64. Only a requested, bounded PNG
    // can take this path. A lost image must not erase other observations.
    out.files.retain(|name, value| {
        if is_screenshot(name) && decode_screenshot(value, invocation.max_bytes).is_err() {
            out.issues
                .push(format!("Invalid remote screenshot: {name}"));
            return false;
        }
        true
    });
    // Keep private redaction literals on the controller. Apply them before
    // returning any text to the executor, including partial output.
    for text in [&mut out.stdout, &mut out.stderr]
        .into_iter()
        .chain(
            out.files
                .iter_mut()
                .filter_map(|(name, value)| (!is_screenshot(name)).then_some(value)),
        )
        .chain(out.issues.iter_mut())
        .chain(out.cleanup_error.iter_mut())
    {
        *text = scrub(std::mem::take(text), &invocation.redact, out.truncated);
        if text.len() > invocation.max_bytes {
            text.truncate(text.floor_char_boundary(invocation.max_bytes));
            out.truncated = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HELLO, MAX_REPLY, Reply};
    use std::fs;
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, duplex};

    #[test]
    fn preserve_a_valid_png_during_text_redaction_and_keep_other_evidence() {
        let mut spec = Invocation::new("/work".into(), None, "playwright".into(), vec![], GRACE);
        spec.redact.push("iVBORw0KGgo".into());
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgYGAAAAAEAAH2FzhVAAAAAElFTkSuQmCC";
        let mut out = Outcome::default();
        out.files.insert("screenshot-1-1.png".into(), png.into());
        out.files
            .insert("screenshot-2-1.png".into(), "invalid".into());
        out.files.insert("trace.txt".into(), "iVBORw0KGgo".into());
        sanitize(&spec, &mut out);
        assert_eq!(out.files["screenshot-1-1.png"], png);
        assert_eq!(out.files["trace.txt"], "[redacted]");
        assert!(!out.files.contains_key("screenshot-2-1.png"));
        assert!(out.issues[0].contains("screenshot-2-1.png"));
    }

    #[test]
    fn ssh_takes_one_alias_and_one_fixed_remote_command() {
        let cmd = ssh(&AuthorizedRemote::new("approved").unwrap());
        let args: Vec<_> = cmd
            .as_std()
            .get_args()
            .map(|x| x.to_str().unwrap())
            .collect();
        assert!(args.ends_with(&["--", "approved", "airstrike-worker"]));
        let private: AuthorizedRemote =
            serde_json::from_str(r#"{"alias":"approved","user_install":true}"#).unwrap();
        assert_eq!(
            ssh(&private).as_std().get_args().last().unwrap(),
            ".local/share/airstrike/bin/airstrike-worker"
        );
        for option in [
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oForwardAgent=no",
            "-oClearAllForwardings=yes",
        ] {
            assert!(args.contains(&option));
        }
    }

    #[tokio::test]
    async fn refusal_before_dispatch_never_uploads_data() -> Result<()> {
        let root = tempdir()?;
        let mut spec = Invocation::new(root.path().into(), None, "pytest".into(), vec![], GRACE);
        let (_tx, rx) = watch::channel(false);
        let mut bytes = Vec::new();
        let wrong = &[1_u8; HELLO.len()][..];
        assert!(exchange(wrong, &mut bytes, &spec, rx).await.is_err());
        assert!(bytes.is_empty());
        spec.resources.insert("shared".into(), root.path().into());
        assert!(protocol::validate(&spec).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn report_lost_cleanup_after_dispatch() -> Result<()> {
        let root = tempdir()?;
        let spec = Invocation::new(root.path().into(), None, "pytest".into(), vec![], GRACE);
        let (_tx, rx) = watch::channel(false);
        let mut bytes = Vec::new();
        let result = exchange(HELLO, &mut bytes, &spec, rx).await?;
        assert_eq!(bytes.last(), Some(&START));
        assert!(result.code.is_none());
        assert!(result.cleanup_error.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn cancellation_signals_eof_and_retains_partial_evidence() -> Result<()> {
        let root = tempdir()?;
        let mut spec = Invocation::new(root.path().into(), None, "pytest".into(), vec![], GRACE);
        spec.redact.push("local-marker".into());
        let (tx, rx) = watch::channel(false);
        let (upload, mut inbound) = duplex(1024);
        let (download, mut outbound) = duplex(1024);
        let controller = exchange(download, upload, &spec, rx);
        let worker = async {
            outbound.write_all(HELLO).await?;
            let active = protocol::receive(&mut inbound, root.path()).await?;
            assert!(active.redact.is_empty());
            tx.send_replace(true);
            assert!(inbound.read_u8().await.is_err());
            let out = Outcome {
                stdout: "partial local-marker".into(),
                cancelled: true,
                ..Outcome::default()
            };
            protocol::write_json(&mut outbound, &Reply::Finished(out), MAX_REPLY).await
        };
        let (result, ()) = tokio::try_join!(controller, worker)?;
        assert_eq!(result.stdout, "partial [redacted]");
        assert!(result.cancelled && !result.timed_out && result.cleanup_error.is_none());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "needs the Linux sandbox and its pytest installation"]
    async fn real_worker_can_collect_source_package_and_runner_evidence() -> Result<()> {
        let tests = tempdir()?;
        let source = tempdir()?;
        let build = tempdir()?;
        fs::write(source.path().join("file"), "source")?;
        fs::write(build.path().join("file"), "build")?;
        fs::write(
            tests.path().join("test_inputs.py"),
            r#"
from pathlib import Path
def test_inputs():
    assert Path("/source/file").read_text() == "source"
    assert Path("/product/file").read_text() == "build"
    Path("scratch").write_text("changed")
"#,
        )?;
        let mut spec = Invocation::new(
            tests.path().into(),
            Some(source.path().into()),
            "pytest".into(),
            vec!["-q".into(), "--junitxml=/output/junit.xml".into()],
            Duration::from_secs(20),
        );
        spec.product_dir = Some(build.path().into());
        spec.outputs.push("junit.xml".into());
        let (_tx, rx) = watch::channel(false);
        let (upload, inbound) = duplex(1024);
        let (download, outbound) = duplex(1024);
        let (out, ()) = tokio::try_join!(
            exchange(download, upload, &spec, rx),
            crate::worker::serve(inbound, outbound)
        )?;
        assert_eq!(out.code, Some(0), "{out:?}");
        assert!(out.files["junit.xml"].contains("test_inputs"));
        assert!(out.cleanup_error.is_none());
        assert!(!tests.path().join("scratch").exists());
        Ok(())
    }
}
