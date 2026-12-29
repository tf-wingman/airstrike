//! Codex app-server v2 over private stdio, one process per operation.
use super::{
    Catalog, Error, Event, Events, INTERRUPT_TIMEOUT, MAX_FRAME, Model, REQUEST_TIMEOUT, Reply,
    Thread, Turn, field, native_id, prepare,
};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;

const PROVIDER: &str = "codex";
mod login;

pub(super) struct Client {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    line: Vec<u8>,
    sequence: u64,
    work: PathBuf,
    version: String,
    identity: String,
}

async fn private_dir(path: &Path) -> Result<(), Error> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(path)
        .await
        .map_err(|_| Error::Configuration)?;
    let metadata = fs::symlink_metadata(path)
        .await
        .map_err(|_| Error::Configuration)?;
    if !metadata.is_dir() {
        return Err(Error::Configuration);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 || metadata.uid() != rustix::process::geteuid().as_raw() {
            return Err(Error::Configuration);
        }
    }
    Ok(())
}

impl Client {
    pub async fn connect(
        binary: &Path,
        state: &Path,
        login_home: Option<&Path>,
    ) -> Result<Self, Error> {
        if !state.is_absolute() || (!binary.is_absolute() && binary != Path::new("codex")) {
            return Err(Error::Configuration);
        }
        private_dir(state).await?;
        let state = fs::canonicalize(state)
            .await
            .map_err(|_| Error::Configuration)?;
        let home = state.join("home");
        let codex = home.join(".codex");
        let work = state.join("work");
        for path in [&home, &codex, &work] {
            private_dir(path).await?;
        }
        // Refuse inherited personal configuration and untrusted project files.
        if fs::read_dir(&work)
            .await
            .map_err(|_| Error::Configuration)?
            .next_entry()
            .await
            .map_err(|_| Error::Configuration)?
            .is_some()
        {
            return Err(Error::Configuration);
        }
        for name in [
            "config.toml",
            "AGENTS.md",
            "AGENTS.override.md",
            "hooks.json",
        ] {
            if fs::try_exists(codex.join(name))
                .await
                .map_err(|_| Error::Configuration)?
            {
                return Err(Error::Configuration);
            }
        }
        let auth_path = match login_home {
            Some(path) => login::shared(path, &codex).await?,
            None => login::isolated(&codex).await?,
        };

        let mut command = Command::new(binary);
        command
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &home)
            .env("CODEX_HOME", &codex)
            .current_dir(&work)
            .args(["app-server", "--stdio", "--strict-config"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for feature in [
            "shell_tool",
            "unified_exec",
            "shell_snapshot",
            "multi_agent",
            "multi_agent_v2",
            "code_mode_host",
            "apps",
            "browser_use",
            "computer_use",
            "hooks",
            "image_generation",
            "plugins",
            "view_image",
        ] {
            command.arg("-c").arg(format!("features.{feature}=false"));
        }
        for option in [
            "web_search=\"disabled\"",
            "mcp_servers={}",
            "shell_environment_policy.inherit=\"none\"",
            "cli_auth_credentials_store=\"file\"",
        ] {
            command.args(["-c", option]);
        }
        let mut process = command.spawn().map_err(|_| Error::Unavailable)?;
        let mut client = Self {
            input: process.stdin.take().ok_or(Error::Unavailable)?,
            output: BufReader::new(process.stdout.take().ok_or(Error::Unavailable)?),
            process,
            sequence: 0,
            line: Vec::new(),
            work,
            version: String::new(),
            identity: String::new(),
        };
        let init = client.rpc("initialize", json!({
            "clientInfo":{"name":"airstrike","title":"AirStrike","version":env!("CARGO_PKG_VERSION")}
        })).await?;
        if Path::new(field(&init, "/codexHome")?) != codex {
            return Err(Error::Configuration);
        }
        client.version = field(&init, "/userAgent")?
            .split_whitespace()
            .next()
            .and_then(|token| token.split_once('/'))
            .map(|(_, version)| version.to_owned())
            .ok_or(Error::Protocol)?;
        client
            .write(json!({"method":"initialized","params":{}}))
            .await?;
        let auth = client
            .rpc("account/read", json!({"refreshToken":false}))
            .await?;
        let account = match auth["account"]["type"].as_str() {
            Some("chatgpt") => {
                let user = auth["userId"]
                    .as_str()
                    .or_else(|| auth["account"]["email"].as_str())
                    .filter(|value| !value.is_empty())
                    .ok_or(Error::Authentication)?;
                json!(["chatgpt", user, auth["account"]["workspaceName"]])
            }
            Some("apiKey") => {
                // The API-key account exposes no stable ID. A fresh login
                // invalidates the binding without reading the key itself.
                let modified = fs::metadata(auth_path)
                    .await
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .ok_or(Error::Authentication)?
                    .as_nanos();
                json!(["apiKey", modified.to_string()])
            }
            _ => return Err(Error::Authentication),
        };
        client.identity = match login_home {
            Some(path) => json!([
                state,
                binary,
                account,
                path,
                auth["workspaceRouting"]["chatgptAccountId"]
            ]),
            None => json!([state, binary, account]),
        }
        .to_string();
        Ok(client)
    }

    /// Let the server flush thread history before the next resume. Dropping
    /// the future during shutdown still kills the child via kill_on_drop.
    pub async fn close(mut self) {
        drop(self.input);
        if timeout(Duration::from_secs(1), self.process.wait())
            .await
            .is_err()
        {
            let _ = self.process.kill().await;
        }
    }

    async fn write(&mut self, message: Value) -> Result<(), Error> {
        let mut line = serde_json::to_vec(&message).map_err(|_| Error::Protocol)?;
        line.push(b'\n');
        timeout(REQUEST_TIMEOUT, self.input.write_all(&line))
            .await
            .map_err(|_| Error::Unavailable)?
            .map_err(|_| Error::Unavailable)
    }

    async fn send(&mut self, method: &str, params: Value) -> Result<u64, Error> {
        self.sequence += 1;
        self.write(json!({"id":self.sequence,"method":method,"params":params}))
            .await?;
        Ok(self.sequence)
    }

    // read_until keeps partially read data in self.line if cancellation wins
    // the select. A provider cannot ask us to allocate an unbounded frame.
    async fn read(&mut self) -> Result<Value, Error> {
        let remaining = MAX_FRAME - self.line.len();
        (&mut self.output)
            .take(remaining as u64)
            .read_until(b'\n', &mut self.line)
            .await
            .map_err(|_| Error::Unavailable)?;
        if self.line.last() != Some(&b'\n') {
            return Err(Error::Unavailable);
        }
        let message = serde_json::from_slice(&self.line).map_err(|_| Error::Protocol)?;
        self.line.clear();
        Ok(message)
    }

    async fn deny(&mut self, message: &Value) -> Result<(), Error> {
        let id = &message["id"];
        let result = match field(message, "/method")? {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({"decision":"decline"})
            }
            "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
            "applyPatchApproval" | "execCommandApproval" => json!({"decision":"abort"}),
            _ => {
                return self
                    .write(json!({
                        "id":id,"error":{"code":-32601,"message":"Unsupported by AirStrike"}
                    }))
                    .await;
            }
        };
        self.write(json!({"id":id,"result":result})).await
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        let id = self.send(method, params).await?;
        loop {
            let mut message = self.read().await?;
            if message["method"].is_string() {
                if !message["id"].is_null() {
                    self.deny(&message).await?;
                }
            } else if message["id"] == id {
                if !message["error"].is_null() {
                    return Err(Error::Rejected);
                }
                return message
                    .get_mut("result")
                    .map(Value::take)
                    .ok_or(Error::Protocol);
            }
        }
    }

    pub async fn catalog(&mut self) -> Result<Catalog, Error> {
        let mut models = Vec::new();
        let mut cursors = HashSet::new();
        let mut cursor = None::<String>;
        loop {
            let page = self
                .rpc(
                    "model/list",
                    json!({
                        "limit":100,"includeHidden":false,"cursor":cursor
                    }),
                )
                .await?;
            for row in page["data"].as_array().ok_or(Error::Protocol)? {
                if row["hidden"] == true {
                    continue;
                }
                let efforts = row["supportedReasoningEfforts"]
                    .as_array()
                    .ok_or(Error::Protocol)?
                    .iter()
                    .map(|setting| field(setting, "/reasoningEffort").map(str::to_owned))
                    .collect::<Result<_, _>>()?;
                models.push(Model {
                    id: field(row, "/model")?.into(),
                    name: field(row, "/displayName")?.into(),
                    efforts,
                    default_effort: row["defaultReasoningEffort"].as_str().map(str::to_owned),
                });
            }
            if page["nextCursor"].is_null() {
                break;
            }
            let next = field(&page, "/nextCursor")?.to_owned();
            if !cursors.insert(next.clone()) {
                return Err(Error::Protocol);
            }
            cursor = Some(next);
        }
        Ok(Catalog {
            version: self.version.clone(),
            models,
        })
    }

    async fn open_thread(&mut self, request: &Turn) -> Result<(Thread, Option<String>), Error> {
        request.check_binding(PROVIDER, &[&self.identity])?;
        self.catalog()
            .await?
            .require(&request.model, request.effort.as_deref())?;
        let mut params = json!({
            "model":request.model,
            "cwd":self.work,
            "sandbox":"read-only",
            "approvalPolicy":"never",
            "developerInstructions":format!("Respond in text only. Do not use tools.\n{}",request.instructions)
        });
        if let Some(effort) = &request.effort {
            params["config"] = json!({"model_reasoning_effort":effort});
        }
        let result = if let Some(thread) = &request.thread {
            params["threadId"] = json!(thread.id);
            params["excludeTurns"] = json!(true);
            self.rpc("thread/resume", params)
                .await
                .map_err(|error| match error {
                    Error::Rejected => Error::LostThread,
                    _ => error,
                })?
        } else {
            self.rpc("thread/start", params).await?
        };
        let id = field(&result, "/thread/id")?;
        if request
            .thread
            .as_ref()
            .is_some_and(|thread| thread.id != id)
        {
            return Err(Error::Binding);
        }
        if result["thread"]["status"]["type"] == "active" {
            return Err(Error::Busy);
        }
        if result["approvalPolicy"] != "never"
            || result["sandbox"]["type"] != "readOnly"
            || result["sandbox"]["networkAccess"] != false
            || Path::new(field(&result, "/cwd")?) != self.work
            || result["instructionSources"]
                .as_array()
                .is_some_and(|sources| !sources.is_empty())
        {
            return Err(Error::Configuration);
        }
        let effort = result["reasoningEffort"].as_str().map(str::to_owned);
        if result["model"] != request.model || request.effort.is_some() && request.effort != effort
        {
            return Err(Error::Mismatch);
        }
        Ok((
            Thread::bind(request.target_id, PROVIDER, &[&self.identity], id)?,
            effort,
        ))
    }

    pub async fn turn(
        &mut self,
        request: Turn,
        cancel: &CancellationToken,
        events: &Events,
    ) -> Result<Reply, Error> {
        let (thread, effort) = prepare(cancel, self.open_thread(&request)).await?;
        events.send(Event::Thread(thread.clone()));
        if cancel.is_cancelled() {
            return Err(Error::Interrupted);
        }
        let submission = self
            .send(
                "turn/start",
                json!({
                    "threadId":thread.id,
                    "model":request.model,
                    "effort":effort,
                    "approvalPolicy":"never",
                    "sandboxPolicy":{"type":"readOnly","networkAccess":false},
                    "input":[{"type":"text","text":request.prompt,"text_elements":[]}]
                }),
            )
            .await
            .map_err(|_| Error::Uncertain)?;
        let mut result = Reply {
            thread,
            turn_id: String::new(),
            model: request.model,
            effort,
            text: String::new(),
        };
        let mut final_text = None;
        let mut interrupt = false;
        let mut deadline = Some(Instant::now() + REQUEST_TIMEOUT);
        let mut early = VecDeque::new();
        let mut early_bytes = 0;
        loop {
            if cancel.is_cancelled() && !interrupt && !result.turn_id.is_empty() && early.is_empty()
            {
                interrupt = true;
                deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
                self.send(
                    "turn/interrupt",
                    json!({
                        "threadId":result.thread.id,"turnId":result.turn_id
                    }),
                )
                .await
                .map_err(|_| Error::Uncertain)?;
            }
            let message = if !result.turn_id.is_empty()
                && let Some(message) = early.pop_front()
            {
                Ok(message)
            } else if let Some(by) = deadline {
                timeout_at(by, self.read())
                    .await
                    .map_err(|_| Error::Uncertain)?
            } else {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => continue,
                    message = self.read() => message,
                }
            }
            .map_err(|_| Error::Uncertain)?;
            if !message["id"].is_null() {
                if message["method"].is_string() {
                    self.deny(&message).await.map_err(|_| Error::Uncertain)?;
                    if message["params"]["threadId"] == result.thread.id
                        && (message["params"]["turnId"].is_null()
                            || message["params"]["turnId"] == result.turn_id)
                    {
                        events.send(Event::PermissionDenied);
                    }
                } else if message["id"] == submission {
                    if !message["error"].is_null() {
                        return Err(Error::Rejected);
                    }
                    let id = field(&message, "/result/turn/id").map_err(|_| Error::Uncertain)?;
                    if !native_id(id) {
                        return Err(Error::Uncertain);
                    }
                    if result.turn_id.is_empty() {
                        result.turn_id = id.into();
                        deadline = None;
                        events.send(Event::Started(id.into()));
                    } else if result.turn_id != id {
                        return Err(Error::Uncertain);
                    }
                }
                continue;
            }
            let params = &message["params"];
            if params["threadId"] != result.thread.id {
                continue;
            }
            // A notification can arrive before the turn/start response.
            // Retain only relevant items until we know the exact turn ID.
            if result.turn_id.is_empty() {
                if message["method"] == "turn/completed"
                    || (message["method"] == "item/completed"
                        && params["item"]["type"] == "agentMessage")
                {
                    early_bytes += message.to_string().len();
                    if early_bytes > MAX_FRAME || early.len() >= 128 {
                        return Err(Error::Uncertain);
                    }
                    early.push_back(message);
                }
                continue;
            }
            match message["method"].as_str() {
                Some("item/completed") if params["turnId"] == result.turn_id => {
                    record_answer(&params["item"], &mut final_text);
                }
                Some("turn/completed") if params["turn"]["id"] == result.turn_id => {
                    let turn = &params["turn"];
                    match turn["status"].as_str() {
                        Some("interrupted") => return Err(Error::Interrupted),
                        Some("failed") => return Err(Error::Failed),
                        Some("completed") => {}
                        _ => return Err(Error::Uncertain),
                    }
                    if let Some(items) = turn["items"].as_array() {
                        for item in items {
                            record_answer(item, &mut final_text);
                        }
                    }
                    result.text = final_text
                        .filter(|text| !text.is_empty())
                        .ok_or(Error::Failed)?;
                    events.send(Event::Delta(result.text.clone()));
                    return Ok(result);
                }
                _ => {}
            }
        }
    }
}

fn record_answer(item: &Value, target: &mut Option<String>) {
    if item["type"] == "agentMessage"
        && matches!(item["phase"].as_str(), Some("final_answer") | None)
        && let Some(text) = item["text"].as_str()
    {
        *target = Some(text.into());
    }
}
