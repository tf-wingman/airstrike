//! Local, text-only AI provider adapters.
//!
//! Connections and thread bindings belong to the backend. Only the backend can
//! establish authority to send a prompt or resume a conversation. Keep raw
//! connection settings, prompts and provider transcripts out of application logs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod codex;
mod opencode;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FRAME: usize = 16 * 1024 * 1024;

/// Supplied by the operator. Each Target requires its own isolated provider state.
/// Do not derive Debug or Serialize here because a connection can hold credentials.
#[derive(Clone)]
pub enum Connection {
    Codex {
        binary: PathBuf,
        state_dir: PathBuf,
    },
    /// Opt in to a local file-backed login. Only authentication and its
    /// rotation locks are shared. Tool settings and history stay Target-local.
    CodexWithLogin {
        binary: PathBuf,
        state_dir: PathBuf,
        login_home: PathBuf,
    },
    OpenCode {
        endpoint: String,
        password: Option<String>,
    },
}

impl Connection {
    async fn connect_codex(&self) -> Result<codex::Client, Error> {
        match self {
            Self::Codex { binary, state_dir } => {
                codex::Client::connect(binary, state_dir, None).await
            }
            Self::CodexWithLogin {
                binary,
                state_dir,
                login_home,
            } => codex::Client::connect(binary, state_dir, Some(login_home)).await,
            Self::OpenCode { .. } => Err(Error::Configuration),
        }
    }

    /// Read the current account's catalog without asking a model to perform work.
    pub async fn discover(&self) -> Result<Catalog, Error> {
        timeout(REQUEST_TIMEOUT, async {
            match self {
                Self::Codex { .. } | Self::CodexWithLogin { .. } => {
                    let mut client = self.connect_codex().await?;
                    let catalog = client.catalog().await;
                    client.close().await;
                    catalog
                }
                Self::OpenCode { endpoint, password } => {
                    opencode::Client::connect(endpoint, password.as_deref(), None)
                        .await
                        .map(|client| client.catalog())
                }
            }
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }

    /// Submit one authorized turn, fully await completion or confirmed interruption.
    /// Signal cancellation through the token and continue polling this future.
    /// Dropping it can leave a request in flight, an uncertain outcome.
    pub async fn turn(
        &self,
        request: Turn,
        cancel: CancellationToken,
        events: Option<UnboundedSender<Event>>,
    ) -> Result<Reply, Error> {
        let events = Events(events);
        match self {
            Self::Codex { .. } | Self::CodexWithLogin { .. } => {
                let mut client = prepare(&cancel, self.connect_codex()).await?;
                let result = client.turn(request, &cancel, &events).await;
                client.close().await;
                result
            }
            Self::OpenCode { endpoint, password } => {
                let client = prepare(
                    &cancel,
                    opencode::Client::connect(endpoint, password.as_deref(), Some(&request.model)),
                )
                .await?;
                client.turn(request, &cancel, &events).await
            }
        }
    }
}

/// Cancellation is definitive before dispatch. Afterwards each adapter must
/// obtain a terminal result from the native provider.
async fn prepare<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(Error::Interrupted),
        result = timeout(REQUEST_TIMEOUT, work) => result.map_err(|_| Error::Unavailable)?,
    }
}

fn field<'a>(value: &'a Value, pointer: &str) -> Result<&'a str, Error> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or(Error::Protocol)
}

struct Events(Option<UnboundedSender<Event>>);

impl Events {
    fn send(&self, event: Event) {
        if let Some(sender) = &self.0 {
            let _ = sender.send(event);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// Native reasoning efforts or variants. An empty list means none advertised.
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Catalog {
    pub version: String,
    pub models: Vec<Model>,
}

impl Catalog {
    /// Check the requested choice exactly, including case. No provider fallback.
    pub fn require(&self, model: &str, effort: Option<&str>) -> Result<&Model, Error> {
        let selected = self
            .models
            .iter()
            .find(|entry| entry.id == model)
            .ok_or(Error::ModelUnavailable)?;
        if let Some(effort) = effort
            && !selected.efforts.iter().any(|entry| entry == effort)
        {
            return Err(Error::EffortUnavailable);
        }
        Ok(selected)
    }
}

/// Durable, server-owned binding. Never accept a client-supplied thread.
/// The fingerprint detects accidental reuse across connection and account changes.
/// It does not authenticate a request.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Thread {
    pub target_id: Uuid,
    pub provider: String,
    pub connection: String,
    pub id: String,
}

impl Thread {
    pub(crate) fn bind(
        target_id: Uuid,
        provider: &str,
        identity: &[&str],
        id: &str,
    ) -> Result<Self, Error> {
        if !native_id(id) {
            return Err(Error::Protocol);
        }
        let mut binding = Sha256::new();
        binding.update(target_id.as_bytes());
        for value in [provider, id].iter().chain(identity) {
            binding.update((value.len() as u64).to_be_bytes());
            binding.update(value.as_bytes());
        }
        Ok(Self {
            target_id,
            provider: provider.into(),
            connection: hex::encode(binding.finalize()),
            id: id.into(),
        })
    }
}

// Native identifiers are interpolated into HTTP path segments.
fn native_id(value: &str) -> bool {
    (1..=256).contains(&value.len())
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
}

#[derive(Clone)]
pub struct Turn {
    pub target_id: Uuid,
    /// None starts a fresh conversation. Independent trials use None every time.
    pub thread: Option<Thread>,
    pub model: String,
    /// None requests the provider default. Some always requires an exact match.
    pub effort: Option<String>,
    pub instructions: String,
    pub prompt: String,
}

impl Turn {
    pub(crate) fn check_binding(&self, provider: &str, identity: &[&str]) -> Result<(), Error> {
        if let Some(thread) = &self.thread
            && Thread::bind(self.target_id, provider, identity, &thread.id)? != *thread
        {
            return Err(Error::Binding);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reply {
    pub thread: Thread,
    pub turn_id: String,
    pub model: String,
    pub effort: Option<String>,
    pub text: String,
}

/// Only visible assistant text and lifecycle events leave the adapters.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub enum Event {
    Thread(Thread),
    Started(String),
    Delta(String),
    PermissionDenied,
}

/// Fixed, user-safe messages. Native errors can include credentials, prompts,
/// paths or private tool traces and must never be forwarded verbatim.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("Provider settings are invalid or do not isolate this Target")]
    Configuration,
    #[error("Local provider unavailable or timed out")]
    Unavailable,
    #[error("Sign in to the dedicated provider account for this Target")]
    Authentication,
    #[error("Unsupported provider protocol or invalid response")]
    Protocol,
    #[error("The requested model is unavailable on this connection")]
    ModelUnavailable,
    #[error("This model does not advertise the requested reasoning setting")]
    EffortUnavailable,
    #[error("The provider selected a different model or reasoning setting")]
    Mismatch,
    #[error("Conversation belongs to a different Target, provider or account")]
    Binding,
    #[error("Provider conversation is unavailable. Start a new conversation")]
    LostThread,
    #[error("A turn is already active on this conversation")]
    Busy,
    #[error("The provider rejected the request")]
    Rejected,
    #[error("The provider reported a failed turn")]
    Failed,
    #[error("The turn was interrupted")]
    Interrupted,
    #[error("The provider may have accepted this turn. Reconcile it before retrying")]
    Uncertain,
}

impl Error {
    pub fn is_uncertain(&self) -> bool {
        matches!(self, Self::Uncertain)
    }

    pub fn is_interrupted(&self) -> bool {
        matches!(self, Self::Interrupted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_native_model_and_effort_choices() {
        let catalog = Catalog {
            version: "2.6.7".into(),
            models: vec![Model {
                id: "openai/gpt-6.1-sol".into(),
                name: "GPT-6.1 Sol".into(),
                efforts: vec!["medium".into()],
                default_effort: None,
            }],
        };
        let model = "openai/gpt-6.1-sol";
        assert!(catalog.require(model, None).is_ok());
        assert!(catalog.require(model, Some("medium")).is_ok());
        assert_eq!(
            catalog.require(model, Some("high")),
            Err(Error::EffortUnavailable)
        );
        assert_eq!(
            catalog.require("gpt-6.1-sol", None),
            Err(Error::ModelUnavailable)
        );
    }

    #[test]
    fn bind_thread_to_exact_provider_account_and_target() {
        let target_id = Uuid::new_v4();
        let identity = &["one", "two"];
        let thread = Thread::bind(target_id, "codex", identity, "native-id").unwrap();
        let mut turn = Turn {
            target_id,
            thread: Some(thread),
            model: "model".into(),
            effort: None,
            instructions: String::new(),
            prompt: String::new(),
        };
        assert_eq!(turn.check_binding("codex", identity), Ok(()));
        assert_eq!(
            turn.check_binding("opencode", identity),
            Err(Error::Binding)
        );
        assert_eq!(
            turn.check_binding("codex", &["one", "three"]),
            Err(Error::Binding)
        );
        assert_eq!(
            turn.check_binding("codex", &["onet", "wo"]),
            Err(Error::Binding)
        );
        turn.target_id = Uuid::new_v4();
        assert_eq!(turn.check_binding("codex", identity), Err(Error::Binding));
        assert_eq!(
            Thread::bind(target_id, "codex", identity, "../id"),
            Err(Error::Protocol)
        );
    }
}
