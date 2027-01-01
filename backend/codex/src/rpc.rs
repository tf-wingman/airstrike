//! Wire formats from `codex app-server generate-ts --experimental`.
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{collections::VecDeque, process::Stdio};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::{Child, Command},
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};
use tokio_util::codec::{Framed, LinesCodec};

use super::{Client, Transport};

trait Pipe: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Pipe for T {}
type Stream = Box<dyn Pipe>;

enum Wire {
    Lines(Framed<Stream, LinesCodec>),
    Socket(Box<WebSocketStream<Stream>>),
}

impl Wire {
    fn lines(stream: Stream) -> Self {
        Self::Lines(Framed::new(
            stream,
            LinesCodec::new_with_max_length(32 << 20),
        ))
    }

    async fn write(&mut self, message: Value) -> Result<()> {
        let text = serde_json::to_string(&message)?;
        match self {
            Self::Lines(io) => io.send(text).await?,
            Self::Socket(io) => io.send(Message::Text(text.into())).await?,
        }
        Ok(())
    }

    async fn read(&mut self) -> Result<Value> {
        const CLOSED: &str = "Codex disconnected before confirming completion. Outcome unknown";
        loop {
            let text = match self {
                Self::Lines(io) => io.next().await.context(CLOSED)??,
                Self::Socket(io) => match io.next().await.context(CLOSED)?? {
                    Message::Text(text) => text.to_string(),
                    Message::Close(_) => bail!(CLOSED),
                    Message::Ping(_) | Message::Pong(_) => continue,
                    _ => bail!("Unexpected binary message from Codex"),
                },
            };
            return serde_json::from_str(&text).context("Invalid Codex protocol message");
        }
    }
}

pub(super) struct Rpc {
    wire: Wire,
    // Dropping the connection also closes our child. The daemon is user-owned.
    _child: Option<Child>,
    next_id: u64,
    pending: VecDeque<Value>,
}

fn command(client: &Client) -> Command {
    let mut cmd = Command::new(&client.program);
    // PostgreSQL and SQLx credentials are never part of an agent assignment.
    for name in ["PGPASSWORD", "PGPASSFILE", "PGSERVICEFILE", "DATABASE_URL"] {
        cmd.env_remove(name);
    }
    cmd.current_dir(&client.cwd)
        .arg("app-server")
        .arg(match client.transport {
            Transport::Proxy => "proxy",
            Transport::Stdio => "--stdio",
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

impl Rpc {
    pub async fn connect(client: &Client) -> Result<Self> {
        let mut child = command(client)
            .spawn()
            .context("Could not connect to the local Codex app-server")?;
        let stream: Stream = Box::new(tokio::io::join(
            child.stdout.take().context("Missing Codex stdout")?,
            child.stdin.take().context("Missing Codex stdin")?,
        ));
        let wire = match client.transport {
            // The proxy pipes a local WebSocket. The URI is only the handshake's Host.
            Transport::Proxy => {
                let (socket, _) = client_async("ws://localhost/", stream)
                    .await
                    .context("Could not open the Codex daemon proxy")?;
                Wire::Socket(Box::new(socket))
            }
            Transport::Stdio => Wire::lines(stream),
        };
        Ok(Self::new(wire, Some(child)))
    }

    fn new(wire: Wire, child: Option<Child>) -> Self {
        Self {
            wire,
            _child: child,
            next_id: 1,
            pending: VecDeque::new(),
        }
    }

    #[cfg(test)]
    pub fn mock(stream: tokio::io::DuplexStream) -> Self {
        Self::new(Wire::lines(Box::new(stream)), None)
    }

    pub async fn initialize(&mut self) -> Result<std::path::PathBuf> {
        let server = self.call("initialize", json!({
            "clientInfo": {"name":"airstrike","title":"AirStrike","version":env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi":true}
        })).await?;
        self.wire.write(json!({"method":"initialized"})).await?;
        Ok(server["codexHome"]
            .as_str()
            .context("Missing Codex home")?
            .into())
    }

    pub async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.wire
            .write(json!({"method":method,"params":params,"id":id}))
            .await?;
        Ok(id)
    }

    // Calls and turn events interleave. Keep events from this thread, even those
    // that arrive before the response to turn/start or turn/steer.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let thread = params["threadId"].as_str().map(str::to_owned);
        let id = self.send(method, params).await?;
        loop {
            let mut msg = self.read().await?;
            if msg["id"] == id {
                if let Some(error) = msg.get("error") {
                    bail!(
                        "Codex {method} failed: {}",
                        error["message"].as_str().unwrap_or("RPC error")
                    );
                }
                ensure!(msg.get("result").is_some(), "Missing Codex {method} result");
                return Ok(msg["result"].take());
            }
            if thread.is_some() && msg["params"]["threadId"].as_str() == thread.as_deref() {
                self.pending.push_back(msg);
            }
        }
    }

    async fn read(&mut self) -> Result<Value> {
        let msg = self.wire.read().await?;
        if msg.get("method").is_some() && msg.get("id").is_some() {
            self.wire.write(json!({
                "id":msg["id"],"error":{"code":-32601,"message":"No tools or approvals are available"}
            })).await?;
            bail!("Unexpected Codex request in an isolated thread");
        }
        Ok(msg)
    }

    pub async fn next(&mut self) -> Result<Value> {
        if let Some(msg) = self.pending.pop_front() {
            return Ok(msg);
        }
        self.read().await
    }
}

#[test]
fn database_environment_is_excluded_in_both_transports() {
    for transport in [Transport::Proxy, Transport::Stdio] {
        let cmd = command(&Client::new("/").transport(transport));
        for key in ["PGPASSWORD", "PGPASSFILE", "PGSERVICEFILE", "DATABASE_URL"] {
            assert!(
                cmd.as_std()
                    .get_envs()
                    .any(|(name, value)| name == key && value.is_none())
            );
        }
    }
}
