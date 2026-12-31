use crate::{Error, credentials::validate_token, display_text, model::*, token_from_env};
use reqwest::{
    Method, RequestBuilder, StatusCode,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    env, fmt,
    net::{Ipv4Addr, Ipv6Addr},
    time::Duration,
};
use url::{Host, Url};
use uuid::Uuid;

pub const DEFAULT_URL: &str = "http://127.0.0.1:8484";
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PROBLEM_BYTES: usize = 16 * 1024;

/// A pooled AirStrike session. Clones share connections. Credentials are never
/// sent in URLs or forwarded through redirects.
#[derive(Clone)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
    authorization: Option<HeaderValue>,
    key: Option<Uuid>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

fn is_loopback(base: &Url) -> bool {
    match base.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Validate the server address before prompting for a token. Display the
/// normalized origin with `url.origin().ascii_serialization()`.
pub fn validate_url(base_url: &str) -> Result<Url, Error> {
    let invalid_url = || {
        Error::local(
            "base_url",
            "use an HTTPS or loopback HTTP URL without credentials, query or fragment",
        )
    };
    let base = Url::parse(base_url).map_err(|_| invalid_url())?;
    if !base.has_host()
        || !(base.scheme() == "https" || (base.scheme() == "http" && is_loopback(&base)))
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err(invalid_url());
    }
    Ok(base)
}

impl Client {
    /// Accept HTTPS or loopback HTTP, with an optional reverse proxy prefix.
    /// The client adds the API version to each request.
    pub fn new(base_url: &str, token: &str) -> Result<Self, Error> {
        let base = validate_url(base_url)?;
        validate_token(token)?;
        let mut authorization = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| Error::local("credentials", "invalid AirStrike token"))?;
        authorization.set_sensitive(true);
        Self::build(base, Some(authorization))
    }

    /// Connect without credentials to a server configured for shared access.
    pub fn open(base_url: &str) -> Result<Self, Error> {
        Self::build(validate_url(base_url)?, None)
    }

    fn build(base: Url, authorization: Option<HeaderValue>) -> Result<Self, Error> {
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("airstrike-sdk/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never());
        if is_loopback(&base) {
            // Never pass loopback credentials to a system proxy or resolve
            // "localhost" through an external DNS service.
            builder = builder.no_proxy().resolve_to_addrs(
                "localhost",
                &[
                    (Ipv4Addr::LOCALHOST, 0).into(),
                    (Ipv6Addr::LOCALHOST, 0).into(),
                ],
            );
        }
        let http = builder
            .build()
            .map_err(|_| Error::local("client", "cannot initialize HTTP client"))?;
        Ok(Self {
            base,
            http,
            authorization,
            key: None,
        })
    }

    /// Use shared access only when neither credential variable is set.
    /// Invalid explicit credentials must never switch to a different principal.
    pub fn from_env_at(url: &str) -> Result<Self, Error> {
        if env::var_os("AIRSTRIKE_TOKEN").is_none() && env::var_os("AIRSTRIKE_TOKEN_FILE").is_none()
        {
            Self::open(url)
        } else {
            Self::new(url, &token_from_env()?)
        }
    }

    /// Read AIRSTRIKE_URL and any configured credentials.
    pub fn from_env() -> Result<Self, Error> {
        let url = match env::var("AIRSTRIKE_URL") {
            Ok(url) => url,
            Err(env::VarError::NotPresent) => DEFAULT_URL.to_owned(),
            Err(_) => return Err(Error::local("base_url", "invalid AIRSTRIKE_URL")),
        };
        Self::from_env_at(&url)
    }

    pub fn has_credentials(&self) -> bool {
        self.authorization.is_some()
    }

    pub fn base_url(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    /// Pin a request ID on a clone for a single operation or its exact replay.
    /// Never reuse that clone with a different endpoint, body or revision.
    /// Ordinary writes on the original client each get a new random UUID.
    #[must_use]
    pub fn with_key(&self, key: Uuid) -> Self {
        Self {
            key: Some(key),
            ..self.clone()
        }
    }

    pub async fn me(&self) -> Result<Me, Error> {
        self.json(self.request(Method::GET, "me")).await
    }

    pub async fn catalog(&self) -> Result<Catalog, Error> {
        self.json(self.request(Method::GET, "catalog")).await
    }

    pub async fn targets(&self) -> Result<Vec<Target>, Error> {
        self.json(self.request(Method::GET, "targets")).await
    }

    pub async fn create_target(&self, body: &CreateTarget) -> Result<Target, Error> {
        self.json(self.request(Method::POST, "targets").json(body))
            .await
    }

    // Paths here are SDK-owned, containing only constants, UUIDs, integers
    // and validated keys. Encode query parameters via RequestBuilder::query.
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self
            .http
            .request(method, format!("{}/api/v1/{path}", self.base_url()));
        match &self.authorization {
            Some(value) => request.header(AUTHORIZATION, value.clone()),
            None => request,
        }
    }

    pub(crate) async fn json<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, Error> {
        let (data, key) = self.bytes(request).await?;
        serde_json::from_slice(&data)
            .map_err(|_| failed("protocol", "invalid JSON response from AirStrike", key))
    }

    pub(crate) async fn bytes(
        &self,
        request: RequestBuilder,
    ) -> Result<(Vec<u8>, Option<Uuid>), Error> {
        let mut request = request
            .build()
            .map_err(|_| Error::local("request", "cannot encode the AirStrike request"))?;
        let key = if request.method().is_safe() {
            None
        } else {
            let key = self.key.unwrap_or_else(Uuid::new_v4);
            request.headers_mut().insert(
                "idempotency-key",
                HeaderValue::from_str(&key.to_string()).expect("UUID header"),
            );
            Some(key)
        };

        // A dropped write can still have committed on the server. Give callers
        // its exact request key for reconciliation instead of guessing.
        let mut response = self.http.execute(request).await.map_err(|error| {
            if error.is_connect() {
                let mut error = failed("connection", "cannot connect to AirStrike", key);
                error.uncertain = false;
                error
            } else if error.is_timeout() {
                failed("timeout", "AirStrike request timed out", key)
            } else {
                failed("transport", "AirStrike request interrupted", key)
            }
        })?;
        let status = response.status();
        // Retain a definitive rejection even if its diagnostic body is corrupt.
        // Bound that body separately before parsing or redacting remote text.
        let limit = if status.is_success() {
            MAX_RESPONSE_BYTES
        } else {
            MAX_PROBLEM_BYTES
        };
        let body_error = |code, message| {
            if status.is_success() {
                failed(code, message, key)
            } else {
                self.rejection(status, &[], key)
            }
        };
        let too_large = || body_error("response_size", "AirStrike response exceeds 64 MiB");
        if response
            .content_length()
            .is_some_and(|len| len > limit as u64)
        {
            return Err(too_large());
        }
        let mut data = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| body_error("transport", "AirStrike response interrupted"))?
        {
            if chunk.len() > limit - data.len() {
                return Err(too_large());
            }
            data.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(self.rejection(status, &data, key));
        }
        Ok((data, key))
    }

    fn rejection(&self, status: StatusCode, data: &[u8], key: Option<Uuid>) -> Error {
        #[derive(Deserialize)]
        struct Problem {
            code: String,
            message: String,
        }
        let Problem { code, message } = serde_json::from_slice(data).unwrap_or_else(|_| Problem {
            code: format!("http_{}", status.as_u16()),
            message: status
                .canonical_reason()
                .unwrap_or("request rejected")
                .to_string(),
        });
        let clean = |value: &str, limit| {
            let text = match &self.authorization {
                Some(header) => {
                    let token = header
                        .to_str()
                        .expect("ASCII token")
                        .trim_start_matches("Bearer ");
                    value.replace(token, "[redacted]")
                }
                None => value.to_owned(),
            };
            display_text(&text)
                .replace(['\n', '\t'], " ")
                .chars()
                .take(limit)
                .collect()
        };
        Error {
            code: clean(&code, 128),
            message: clean(&message, 2048),
            status: Some(status.as_u16()),
            key,
            uncertain: key.is_some()
                && (status.is_server_error()
                    || status.is_redirection()
                    || status == StatusCode::REQUEST_TIMEOUT),
        }
    }
}

fn failed(code: &str, message: &str, key: Option<Uuid>) -> Error {
    Error {
        key,
        uncertain: key.is_some(),
        ..Error::local(code, message)
    }
}
