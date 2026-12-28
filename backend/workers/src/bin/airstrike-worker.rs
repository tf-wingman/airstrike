//! A forced SSH command processes one request and exits. The profile and
//! journal never come from the caller and this endpoint never forwards SSH.

use std::{
    fs::OpenOptions,
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use airstrike_model::strict_json;
use airstrike_workers::{
    Invocation, MAX_INPUT_BYTES, Outcome, Worker, WorkerLog, WorkerProfile,
    ssh::{MAX_REQUEST_BYTES, MAX_REQUEST_WIRE_BYTES, MAX_RESPONSE_BYTES, Request, Response},
};
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const IO_DEADLINE: Duration = Duration::from_secs(15);
const MAX_CONFIG_BYTES: usize = 1024 * 1024;
const MAX_LIVE_LOG_BYTES: usize = 4 * 1024 * 1024;

#[derive(Parser)]
#[command(
    version,
    about = "AirStrike single-request worker for a dedicated SSH host"
)]
struct Cli {
    /// Private configuration owned by the worker account
    #[arg(
        long,
        global = true,
        env = "AIRSTRIKE_WORKER_CONFIG",
        hide_env_values = true,
        default_value = "/etc/airstrike/worker.json"
    )]
    config: PathBuf,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Handle one newline-delimited request on stdin
    Serve,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    target_id: Uuid,
    data_dir: PathBuf,
    profile: WorkerProfile,
}

fn load(path: &Path) -> Result<Config> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no preconditions.
        ensure!(metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o077 == 0);
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_CONFIG_BYTES);
    let value = strict_json(std::str::from_utf8(&bytes)?)?;
    let profile = &value["profile"];
    ensure!(profile.is_object());
    if let Some(commands) = profile["commands"].as_object() {
        ensure!(commands.values().all(serde_json::Value::is_object));
    }
    ensure!(profile["browser"].is_null() || profile["browser"].is_object());
    let config: Config = serde_json::from_value(value)?;
    ensure!(!config.target_id.is_nil() && config.data_dir.is_absolute());
    ensure!(config.profile.ssh.is_none() && !config.profile.identity.trim().is_empty());
    Ok(config)
}

// Skip unrelated values rather than materializing a large tree of arbitrary
// JSON. Only the two base64 strings can earn a larger request allowance.
#[derive(Deserialize)]
struct Envelope {
    invocation: InputBudget,
}

#[derive(Deserialize)]
struct InputBudget {
    #[serde(deserialize_with = "encoded_bytes")]
    inputs: usize,
}

fn encoded_bytes<'de, D: serde::Deserializer<'de>>(de: D) -> Result<usize, D::Error> {
    use serde::de::{Error, SeqAccess, Visitor};

    #[derive(Deserialize)]
    struct FileData<'a> {
        #[serde(borrow)]
        data: std::borrow::Cow<'a, str>,
    }

    struct Measure;
    impl<'de> Visitor<'de> for Measure {
        type Value = usize;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("up to two phase inputs")
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut files: S) -> Result<usize, S::Error> {
            let mut total = 0;
            let mut count = 0;
            while let Some(file) = files.next_element::<FileData>()? {
                count += 1;
                if count > 2 || file.data.len() > MAX_INPUT_BYTES.div_ceil(3) * 4 {
                    return Err(S::Error::custom("phase input limit exceeded"));
                }
                total += file.data.len();
            }
            Ok(total)
        }
    }
    de.deserialize_seq(Measure)
}

async fn read_request() -> Result<Request> {
    // Wait for EOF to exclude a second request before any effect can start.
    let mut bytes = Vec::new();
    let mut stdin = tokio::io::stdin().take(MAX_REQUEST_WIRE_BYTES as u64 + 2);
    timeout(IO_DEADLINE, stdin.read_to_end(&mut bytes)).await??;
    ensure!(bytes.pop() == Some(b'\n') && bytes.len() <= MAX_REQUEST_WIRE_BYTES);
    ensure!(!bytes.contains(&b'\n'));
    if bytes.len() > MAX_REQUEST_BYTES {
        let envelope: Envelope = serde_json::from_slice(&bytes)?;
        ensure!(bytes.len() <= MAX_REQUEST_BYTES + envelope.invocation.inputs);
    }
    // Serde structs and internally tagged enums can also accept positional
    // arrays. Require named records at every dispatch boundary. The worker
    // independently checks decoded bytes, names, ordering and Host grants.
    let value = strict_json(std::str::from_utf8(&bytes)?)?;
    drop(bytes);
    ensure!(value.is_object());
    if let Some(invocation) = value.get("invocation") {
        ensure!(invocation["task"].is_object());
        if let Some(inputs) = invocation.get("inputs") {
            ensure!(
                inputs
                    .as_array()
                    .is_some_and(|files| files.iter().all(serde_json::Value::is_object))
            );
        }
    }
    Ok(serde_json::from_value(value)?)
}

async fn send(mut bytes: Vec<u8>) -> Result<()> {
    ensure!(bytes.len() <= MAX_RESPONSE_BYTES);
    bytes.push(b'\n');
    let mut output = tokio::io::stdout();
    timeout(IO_DEADLINE, async {
        output.write_all(&bytes).await?;
        output.flush().await
    })
    .await??;
    Ok(())
}

async fn stream(mut rx: mpsc::Receiver<WorkerLog>) -> Result<bool> {
    let mut remaining = MAX_LIVE_LOG_BYTES;
    let mut dropped = false;
    while let Some(log) = rx.recv().await {
        let bytes = serde_json::to_vec(&Response::Log { log })?;
        if !dropped && bytes.len() < remaining {
            remaining -= bytes.len() + 1;
            send(bytes).await?;
        } else {
            dropped = true;
        }
    }
    Ok(dropped)
}

#[cfg(unix)]
async fn interrupted() -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut hup = signal(SignalKind::hangup())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    // SSH without a PTY may close the output pipe without sending SIGHUP.
    // stdin EOF is normal framing and cannot serve as a disconnect signal.
    let mut output = libc::pollfd {
        fd: libc::STDOUT_FILENO,
        events: 0,
        revents: 0,
    };
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            _ = hup.recv() => break,
            _ = term.recv() => break,
            _ = interrupt.recv() => break,
            _ = tick.tick() => {
                // SAFETY: poll borrows one initialized descriptor for this call.
                let count = unsafe { libc::poll(&mut output, 1, 0) };
                if count > 0 {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
async fn interrupted() -> Result<()> {
    Ok(tokio::signal::ctrl_c().await?)
}

async fn invoke(worker: &Worker, invocation: Invocation) -> Result<Outcome> {
    let cancel = CancellationToken::new();
    let (tx, rx) = mpsc::channel(16);
    let work = async {
        let delivery = async {
            let result = stream(rx).await;
            if result.is_err() {
                cancel.cancel();
            }
            result
        };
        let (mut outcome, logs) = tokio::join!(
            worker.invoke(invocation, cancel.clone(), Some(tx)),
            delivery
        );
        if logs? {
            outcome.note_log_gap();
        }
        Ok(outcome)
    };
    tokio::pin!(work);
    tokio::select! {
        biased;
        signal = interrupted() => {
            signal?;
            // Let the worker complete cleanup and persist its receipt even
            // when a disconnected caller cannot receive the final response.
            cancel.cancel();
            work.await
        }
        result = &mut work => result,
    }
}

async fn serve(path: &Path) -> Result<(), &'static str> {
    let config = load(path).map_err(|_| "Worker configuration rejected")?;
    let request = read_request().await.map_err(|_| "Invalid worker request")?;
    let worker =
        Worker::new(config.profile, config.data_dir).map_err(|_| "Worker initialization failed")?;
    let allowed = |identity: &str, invocation: &Invocation| {
        identity == worker.profile().identity && invocation.target_id == config.target_id
    };
    let response = match request {
        Request::Probe {} => Response::Probe {
            probe: worker.probe().await.map_err(|_| "Worker probe failed")?,
        },
        Request::Invoke {
            identity,
            invocation,
        } => {
            let outcome = if allowed(&identity, &invocation) {
                invoke(&worker, invocation)
                    .await
                    .map_err(|_| "Worker delivery interrupted")?
            } else {
                Outcome::blocked("Worker identity or Target mismatch")
            };
            Response::Outcome { outcome }
        }
        Request::Receipt {
            identity,
            invocation,
        } => {
            let receipt = if allowed(&identity, &invocation) {
                worker.receipt(&invocation).await.ok().flatten()
            } else {
                None
            };
            Response::Outcome {
                outcome: receipt
                    .unwrap_or_else(|| Outcome::uncertain("No verified worker receipt")),
            }
        }
    };
    let bytes = serde_json::to_vec(&response).map_err(|_| "Invalid worker reply")?;
    send(bytes).await.map_err(|_| "Worker reply interrupted")
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        eprintln!("Worker runtime unavailable");
        return ExitCode::FAILURE;
    };
    let result = match cli.action {
        Action::Serve => runtime.block_on(serve(&cli.config)),
    };
    // Tokio stdio may still have a blocked OS read or write after an I/O deadline.
    runtime.shutdown_timeout(Duration::from_millis(250));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Parse errors and operating system diagnostics can contain private values.
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
