use super::protocol::{self, HELLO, MAX_REPLY, Reply};
use airstrike_sandbox::{Invocation, Outcome};
use anyhow::{Result, ensure};
use std::time::Duration;
use tokio::{
    io::{self, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::watch,
    time::timeout,
};

/// Serve a single approved job on stdin/stdout. This is the SSH entry point.
/// The worker never opens a listener or accepts an arbitrary shell command.
pub async fn worker() -> Result<()> {
    serve(BufReader::new(io::stdin()), io::stdout()).await
}

async fn supervise(request: Invocation, from: &mut (impl AsyncRead + Unpin)) -> Result<Outcome> {
    let (stop, cancel) = watch::channel(false);
    let run = airstrike_sandbox::run(&request, cancel);
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => result,
        _ = from.read_u8() => {
            // EOF, a read error or unsolicited data all end the assignment.
            stop.send_replace(true);
            run.await
        }
    }
}

pub(crate) async fn serve(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
) -> Result<()> {
    ensure!(
        cfg!(target_os = "linux"),
        "remote worker requires Linux isolation"
    );
    to.write_all(HELLO).await?;
    to.flush().await?;
    let mut builder = tempfile::Builder::new();
    builder.prefix("airstrike-remote-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let root = builder.tempdir()?;
    let upload = protocol::receive(&mut from, root.path());
    let mut reply = match timeout(Duration::from_secs(300), upload).await {
        Ok(Ok(command)) => match supervise(command, &mut from).await {
            Ok(outcome) => Reply::Finished(outcome),
            Err(_) => Reply::Blocked,
        },
        _ => Reply::Blocked,
    };
    if root.close().is_err() {
        let mut result = match reply {
            Reply::Finished(outcome) => outcome,
            Reply::Blocked => Outcome::default(),
        };
        let prior = result
            .cleanup_error
            .take()
            .map(|e| format!("{e}. "))
            .unwrap_or_default();
        result.cleanup_error = Some(format!("{prior}Cannot remove remote snapshots"));
        reply = Reply::Finished(result);
    }
    protocol::write_json(&mut to, &reply, MAX_REPLY).await
}
