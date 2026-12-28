//! OpenCode 2.6 HTTP API. A prompt receipt only acknowledges an inbox item.
//! Reconcile the matching user entry, assistant and idle messages together.
use super::{
    Catalog, Error, Event, Events, INTERRUPT_TIMEOUT, MAX_FRAME, Model, REQUEST_TIMEOUT, Reply,
    Thread, Turn, field, native_id, prepare,
};
use reqwest::{Method, StatusCode, redirect};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, time::Duration};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use url::{Host, Url};
use uuid::Uuid;

const PROVIDER: &str = "opencode";
const POLL_INTERVAL: Duration = Duration::from_millis(400);

pub(super) struct Client<'a> {
    http: reqwest::Client,
    root: Url,
    password: Option<&'a str>,
    version: String,
    // A provider may include credentials in model.settings. Retain only an
    // opaque fingerprint alongside the public fields from its catalog.
    models: Vec<(Model, String)>,
}

fn endpoint_url(endpoint: &str) -> Result<Url, Error> {
    let url = Url::parse(endpoint).map_err(|_| Error::Configuration)?;
    let loopback = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !loopback
        || url.scheme() != "http"
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Configuration);
    }
    Ok(url)
}

fn deny_all() -> Value {
    json!([{"action":"*","resource":"*","effect":"deny"}])
}

fn model_matches(actual: &Value, expected: &Value) -> bool {
    actual["providerID"] == expected["providerID"]
        && actual["id"] == expected["id"]
        && (expected["variant"].is_null() || actual["variant"] == expected["variant"])
}

fn rows(value: &Value) -> Result<&[Value], Error> {
    value["data"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::Protocol)
}

impl<'a> Client<'a> {
    pub async fn connect(
        endpoint: &str,
        password: Option<&'a str>,
        requested: Option<&str>,
    ) -> Result<Self, Error> {
        let root = endpoint_url(endpoint)?;
        let http = reqwest::Client::builder()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| Error::Configuration)?;
        let mut client = Self {
            http,
            root,
            password,
            version: String::new(),
            models: Vec::new(),
        };
        let info = client.get("info").await?;
        client.version = field(&info, "/version")?.into();
        if !client.version.starts_with("2.6.") {
            return Err(Error::Protocol);
        }
        let pid = info["pid"].as_u64().ok_or(Error::Protocol)?;
        // At startup the built-in models can appear before configured providers.
        // Refresh this read-only snapshot briefly, never retrying the prompt.
        let mut response = client.get("model").await?;
        let selected = requested.and_then(|id| id.split_once('/'));
        for _ in 0..10 {
            if rows(&response)?.iter().any(|row| {
                selected
                    .is_none_or(|(provider, id)| row["providerID"] == provider && row["id"] == id)
            }) {
                break;
            }
            sleep(POLL_INTERVAL).await;
            response = client.get("model").await?;
        }
        let directory = field(&response, "/location/directory")?;
        for row in rows(&response)? {
            if row["enabled"] != true || row["type"].as_str().is_some_and(|kind| kind != "chat") {
                continue;
            }
            let provider = field(row, "/providerID")?;
            let native = field(row, "/id")?;
            let model = Model {
                id: format!("{provider}/{native}"),
                name: field(row, "/name")?.to_owned(),
                efforts: row["variants"]
                    .as_array()
                    .ok_or(Error::Protocol)?
                    .iter()
                    .map(|entry| field(entry, "/id").map(str::to_owned))
                    .collect::<Result<_, _>>()?,
                default_effort: row["experimental"]["defaultVariant"]
                    .as_str()
                    .map(str::to_owned),
            };
            let fingerprint = json!([
                client.root.as_str(),
                info["hostname"],
                pid,
                directory,
                provider,
                row["settings"]["baseURL"],
                row["settings"]["apiKey"]
            ])
            .to_string();
            client
                .models
                .push((model, hex::encode(Sha256::digest(fingerprint))));
        }
        Ok(client)
    }

    pub fn catalog(&self) -> Catalog {
        Catalog {
            version: self.version.clone(),
            models: self.models.iter().map(|(model, _)| model.clone()).collect(),
        }
    }

    async fn get(&self, path: &str) -> Result<Value, Error> {
        self.call(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, Error> {
        self.call(Method::POST, path, Some(body)).await
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, Error> {
        let url = self
            .root
            .join(&format!("api/{path}"))
            .map_err(|_| Error::Configuration)?;
        // 2.6 starts listening before the service is ready. Only retry this
        // read-only readiness check, never session creation or a prompt.
        let mut probes = if method == Method::GET && path == "info" {
            10
        } else {
            0
        };
        let mut response = loop {
            let mut request = self.http.request(method.clone(), url.clone());
            if let Some(password) = self.password {
                request = request.basic_auth("opencode", Some(password));
            }
            if let Some(body) = &body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(|_| Error::Unavailable)?;
            if probes == 0 || response.status() != StatusCode::SERVICE_UNAVAILABLE {
                break response;
            }
            probes -= 1;
            sleep(POLL_INTERVAL).await;
        };
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Error::Authentication),
            StatusCode::NOT_FOUND => return Err(Error::LostThread),
            StatusCode::NO_CONTENT => return Ok(Value::Null),
            status if status.is_success() => {}
            status if status.is_client_error() => return Err(Error::Rejected),
            _ => return Err(Error::Unavailable),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
            if chunk.len() > MAX_FRAME - body.len() {
                return Err(Error::Protocol);
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| Error::Protocol)
    }

    async fn open_thread(&self, request: &Turn) -> Result<(Thread, Value), Error> {
        self.catalog()
            .require(&request.model, request.effort.as_deref())?;
        let (_, identity) = self
            .models
            .iter()
            .find(|(model, _)| model.id == request.model)
            .ok_or(Error::ModelUnavailable)?;
        request.check_binding(PROVIDER, &[identity])?;
        let (provider, name) = request
            .model
            .split_once('/')
            .ok_or(Error::ModelUnavailable)?;
        let mut model = json!({"providerID":provider,"id":name});
        if let Some(variant) = &request.effort {
            model["variant"] = json!(variant);
        }
        let metadata = json!({"airstrikeTarget":request.target_id});
        let mut session = match &request.thread {
            Some(thread) => self.get(&format!("session/{}",thread.id)).await?,
            None => self.post("session", json!({
                "title":"AirStrike","permissions":deny_all(),"model":model,"metadata":metadata
            })).await?,
        };
        let id = field(&session, "/data/id")?.to_owned();
        let thread = Thread::bind(request.target_id, PROVIDER, &[identity], &id)?;
        if session["data"]["metadata"] != metadata
            || request
                .thread
                .as_ref()
                .is_some_and(|existing| existing != &thread)
        {
            return Err(Error::Binding);
        }
        if session["data"]["permissions"] != deny_all() {
            return Err(Error::Configuration);
        }
        if request.thread.is_some() {
            let time = &session["data"]["time"];
            if time["busy"].as_u64() > time["idle"].as_u64()
                || !rows(&self.get(&format!("session/{id}/inbox")).await?)?.is_empty()
            {
                return Err(Error::Busy);
            }
            if session["data"]["model"] != model {
                self.post(&format!("session/{id}/model"), json!({"model":model}))
                    .await?;
                session = self.get(&format!("session/{id}")).await?;
                if session["data"]["id"] != id
                    || session["data"]["permissions"] != deny_all()
                    || session["data"]["metadata"] != metadata
                {
                    return Err(Error::Binding);
                }
            }
        }
        if !model_matches(&session["data"]["model"], &model) {
            return Err(Error::Mismatch);
        }
        Ok((thread, model))
    }

    pub async fn turn(
        &self,
        request: Turn,
        cancel: &CancellationToken,
        events: &Events,
    ) -> Result<Reply, Error> {
        let (thread, model) = prepare(cancel, self.open_thread(&request)).await?;
        let path = format!("session/{}", thread.id);
        let message = format!("msg_{}", Uuid::new_v4().simple());
        events.send(Event::Thread(thread.clone()));
        if cancel.is_cancelled() {
            return Err(Error::Interrupted);
        }
        let text = format!(
            "Respond in text only. Do not use tools.\n{}\n\n{}",
            request.instructions, request.prompt
        );
        let receipt = self
            .post(&format!("{path}/prompt"), json!({"id":message,"text":text}))
            .await
            .map_err(|err| match err {
                Error::Rejected | Error::Authentication | Error::LostThread => err,
                _ => Error::Uncertain,
            })?;
        if receipt["data"]["id"] != message || receipt["data"]["sessionID"] != thread.id {
            return Err(Error::Uncertain);
        }
        events.send(Event::Started(message.clone()));
        let mut denied = HashSet::new();
        let reply = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                timeout(INTERRUPT_TIMEOUT, async {
                    // The inbox item can still be queued when cancellation arrives.
                    // Deleting an already delivered item is a no-op in OpenCode.
                    self.call(Method::DELETE, &format!("{path}/inbox/{message}"), None)
                        .await.map_err(|_| Error::Uncertain)?;
                    self.call(Method::POST,&format!("{path}/interrupt?resume=false"),None)
                        .await.map_err(|_| Error::Uncertain)?;
                    self.observe(&thread,&message,&model,events,&mut denied).await
                }).await.map_err(|_| Error::Uncertain)?
            }
            reply = self.observe(&thread,&message,&model,events,&mut denied) => reply,
        }?;
        events.send(Event::Delta(reply.text.clone()));
        Ok(reply)
    }

    async fn observe(
        &self,
        thread: &Thread,
        message: &str,
        model: &Value,
        events: &Events,
        denied: &mut HashSet<String>,
    ) -> Result<Reply, Error> {
        let path = format!("session/{}", thread.id);
        loop {
            if let Some(result) = self
                .outcome(thread, message, model)
                .await
                .map_err(|_| Error::Uncertain)?
            {
                return result;
            }
            let pending = self
                .get(&format!("{path}/permission"))
                .await
                .map_err(|_| Error::Uncertain)?;
            for permission in rows(&pending).map_err(|_| Error::Uncertain)? {
                let id = field(permission, "/id").map_err(|_| Error::Uncertain)?;
                if !native_id(id) || permission["sessionID"] != thread.id {
                    return Err(Error::Uncertain);
                }
                if !denied.contains(id) {
                    self.post(
                        &format!("{path}/permission/{id}/reply"),
                        json!({"decision":"reject"}),
                    )
                    .await
                    .map_err(|_| Error::Uncertain)?;
                    denied.insert(id.into());
                    events.send(Event::PermissionDenied);
                }
            }
            sleep(POLL_INTERVAL).await;
        }
    }

    /// Pages run newest to oldest. The first user entry must be ours, and
    /// a later idle marker must exist before an assistant answer is final.
    async fn outcome(
        &self,
        thread: &Thread,
        message: &str,
        expected: &Value,
    ) -> Result<Option<Result<Reply, Error>>, Error> {
        let path = format!("session/{}/message", thread.id);
        let mut query = "order=desc&limit=100".to_owned();
        let mut cursors = HashSet::new();
        let mut idle = None;
        let mut answer = None;
        loop {
            let page = self.get(&format!("{path}?{query}")).await?;
            if rows(&page)?.is_empty() {
                return Ok(None);
            }
            for row in rows(&page)? {
                match field(row, "/type")? {
                    "idle" if idle.is_none() => idle = Some(field(row, "/outcome")?.to_owned()),
                    "assistant" if answer.is_none() && idle.is_some() => answer = Some(row.clone()),
                    "user" => {
                        if row["id"] != message || idle.is_none() {
                            return Ok(None);
                        }
                        return Ok(Some(match idle.as_deref() {
                            Some("interrupted") => Err(Error::Interrupted),
                            Some("failed") => Err(Error::Failed),
                            Some("succeeded") => finish(thread, message, expected, answer.as_ref()),
                            _ => Err(Error::Uncertain),
                        }));
                    }
                    _ => {}
                }
            }
            let Some(cursor) = page["cursor"]["next"].as_str() else {
                return Ok(None);
            };
            if !cursors.insert(cursor.to_owned()) {
                return Err(Error::Protocol);
            }
            query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("cursor", cursor)
                .append_pair("limit", "100")
                .finish();
        }
    }
}

fn finish(
    thread: &Thread,
    message: &str,
    expected: &Value,
    assistant: Option<&Value>,
) -> Result<Reply, Error> {
    let assistant = assistant.ok_or(Error::Failed)?;
    let actual = &assistant["model"];
    if !model_matches(actual, expected) {
        return Err(Error::Mismatch);
    }
    if assistant["finish"] != "stop" || !assistant["error"].is_null() {
        return Err(Error::Failed);
    }
    let text = assistant["content"]
        .as_array()
        .ok_or(Error::Failed)?
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str())
        .collect::<String>();
    if text.is_empty() {
        return Err(Error::Failed);
    }
    Ok(Reply {
        thread: thread.clone(),
        turn_id: message.into(),
        model: format!(
            "{}/{}",
            field(actual, "/providerID")?,
            field(actual, "/id")?
        ),
        effort: actual["variant"].as_str().map(str::to_owned),
        text,
    })
}
