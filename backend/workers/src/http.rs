//! Single-request observations. The invoking worker owns the attempt deadline,
//! cancellation, journal and redaction of response evidence.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use airstrike_model::Task;
use reqwest::{Client, Method, Response, header};
use url::{Host, Position, Url};

use crate::{Outcome, WorkerProfile};

const MAX_URL: usize = 8 * 1024;
const MAX_BODY: usize = 64 * 1024;

// Check the raw authority as well as the normalized URL. The URL parser
// otherwise accepts numeric IPv4 aliases, empty userinfo, and extra slashes.
fn parse_url(raw: &str, origin_only: bool) -> Option<Url> {
    if raw.len() > MAX_URL
        || raw.contains(|c: char| c == '\\' || c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if origin_only && !matches!(&rest[authority.len()..], "" | "/") {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !scheme.eq_ignore_ascii_case(url.scheme())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return None;
    }
    let canonical = &url[Position::BeforeHost..Position::AfterPort];
    if !(authority.eq_ignore_ascii_case(canonical)
        || (url.port().is_none()
            && authority
                .eq_ignore_ascii_case(&format!("{canonical}:{}", url.port_or_known_default()?))))
    {
        return None;
    }
    if let Host::Domain(domain) = url.host()?
        && (domain.len() > 253
            || domain.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || !label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            }))
    {
        return None;
    }
    Some(url)
}

pub(crate) fn validate_origin(origin: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        parse_url(origin, true).is_some(),
        "Expected an HTTP or HTTPS origin with a canonical host and optional port"
    );
    Ok(())
}

fn approved_url(profile: &WorkerProfile, raw: &str) -> Option<Url> {
    let url = parse_url(raw, false)?;
    let origin = url.origin();
    profile
        .allowed_origins
        .iter()
        .any(|grant| parse_url(grant, true).is_some_and(|url| url.origin() == origin))
        .then_some(url)
}

pub(crate) fn allowed_url(profile: &WorkerProfile, url: &str) -> bool {
    approved_url(profile, url).is_some()
}

// An operator can grant a private address explicitly by IP. A DNS grant
// must never silently become permission to contact a local service.
fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_documentation()
                && !matches!(
                    v4.octets(),
                    [0 | 224.., ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18 | 19, ..]
                )
        }
        IpAddr::V6(v6) => {
            // Global unicast only, excluding special, documentation and tunnel ranges.
            matches!(v6.segments()[0], 0x2000..=0x3fff)
                && !matches!(
                    v6.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
                )
        }
    }
}

// The scheduler can opt into read-only retries only when we know that no HTTP
// request was sent. Never derive this marker from the text of a diagnostic.
fn not_connected(message: &str) -> Outcome {
    Outcome {
        data: serde_json::json!({"transport": "not_connected"}),
        ..Outcome::error(message)
    }
}

async fn client(url: &Url) -> Result<Client, Box<Outcome>> {
    let mut builder = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_gzip()
        .no_deflate()
        .no_brotli()
        .no_zstd();
    if let Some(Host::Domain(domain)) = url.host() {
        let port = url.port_or_known_default().expect("checked HTTP scheme");
        let addresses = if domain == "localhost" {
            vec![
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
            ]
        } else {
            let addresses: Vec<_> = tokio::net::lookup_host((domain, port))
                .await
                .map_err(|_| not_connected("HTTP name resolution failed"))?
                .collect();
            if addresses.is_empty() {
                return Err(not_connected("HTTP name resolved to no addresses").into());
            }
            if addresses
                .iter()
                .any(|address| !public_address(address.ip()))
            {
                return Err(Outcome::blocked(
                    "HTTP name resolved to a restricted address. Use an explicit IP origin for private services",
                ).into());
            }
            addresses
        };
        // The connection uses these addresses without a second DNS lookup.
        // Keep the original hostname for the Host header and TLS verification.
        builder = builder.resolve_to_addrs(domain, &addresses);
    }
    builder
        .build()
        .map_err(|_| Outcome::error("HTTP client setup failed").into())
}

fn lost_response(read_only: bool) -> Outcome {
    if read_only {
        Outcome::error("HTTP response missing or incomplete")
    } else {
        Outcome::uncertain("HTTP response missing or incomplete. Verify the effect before retrying")
    }
}

async fn observe(mut response: Response, read_only: bool) -> Outcome {
    // Reqwest reports the body size hint, so a HEAD response can describe
    // a large resource without being mistaken for a large transfer.
    if response
        .content_length()
        .is_some_and(|size| size > MAX_BODY as u64)
    {
        return Outcome::error("HTTP response exceeds 64 KiB");
    }
    let encoded = response
        .headers()
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .any(|value| !value.as_bytes().eq_ignore_ascii_case(b"identity"));
    let mut bytes = Vec::new();
    while let Some(chunk) = match response.chunk().await {
        Ok(chunk) => chunk,
        Err(_) => return lost_response(read_only),
    } {
        if encoded && !chunk.is_empty() {
            return Outcome::error("HTTP response requires an unsupported content encoding");
        }
        if bytes.len() + chunk.len() > MAX_BODY {
            return Outcome::error("HTTP response exceeds 64 KiB");
        }
        bytes.extend_from_slice(&chunk);
    }
    let Ok(stdout) = String::from_utf8(bytes) else {
        return Outcome::error("HTTP response is not UTF-8");
    };
    let mut result = Outcome::completed();
    result.data = serde_json::from_str(&stdout).unwrap_or_default();
    result.stdout = stdout;
    result
}

pub(crate) async fn execute(profile: &WorkerProfile, task: &Task) -> Outcome {
    let Task::Http { url, method, body } = task else {
        return Outcome::blocked("HTTP worker requires an HTTP task");
    };
    let Some(url) = approved_url(profile, url) else {
        return Outcome::blocked("HTTP URL is invalid or outside the approved origins");
    };
    let verb = if method.is_empty() { "GET" } else { method };
    let Some(method) = [
        Method::GET,
        Method::HEAD,
        Method::OPTIONS,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
    ]
    .into_iter()
    .find(|candidate| verb.eq_ignore_ascii_case(candidate.as_str())) else {
        return Outcome::blocked("Unsupported HTTP method");
    };
    let read_only = method.is_safe();
    if body.len() > MAX_BODY || (read_only && !body.is_empty()) {
        return Outcome::blocked("HTTP bodies require a write method and at most 64 KiB");
    }
    let client = match client(&url).await {
        Ok(client) => client,
        Err(outcome) => return *outcome,
    };
    let mut request = client
        .request(method, url)
        .header(header::ACCEPT_ENCODING, "identity");
    if !body.is_empty() {
        let mime = if serde_json::from_str::<serde_json::Value>(body).is_ok() {
            "application/json"
        } else {
            "text/plain; charset=utf-8"
        };
        request = request
            .header(header::CONTENT_TYPE, mime)
            .body(body.clone());
    }
    // Reqwest errors may include the full request URL. Return fixed messages.
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) if error.is_connect() => return not_connected("HTTP connection failed"),
        Err(error) if error.is_builder() => return Outcome::error("HTTP request setup failed"),
        Err(_) => return lost_response(read_only),
    };
    let status = response.status().as_u16();
    let mut result = observe(response, read_only).await;
    result.http_status = Some(status);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutcomeState;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::timeout;

    fn profile(origin: &str) -> WorkerProfile {
        WorkerProfile {
            allowed_origins: vec![origin.to_owned()],
            ..Default::default()
        }
    }

    fn task(url: &str, method: &str, body: &str) -> Task {
        Task::Http {
            url: url.into(),
            method: method.into(),
            body: body.into(),
        }
    }

    #[test]
    fn exact_origin_checks_precede_resolution() {
        for valid in [
            "http://[::1]:8080",
            "HTTP://127.0.0.1:80/",
            "https://example.test",
            "https://example.test:443/",
        ] {
            validate_origin(valid).unwrap();
        }
        for invalid in [
            "",
            "ftp://example.test",
            "https://*.test",
            "https://example.test#",
            "https://example.test?",
            "http://example.test/path/..",
            "http://example.test//",
            "https://example.test:0",
            "http://@example.test",
            "http://127.1",
            "http://0x7f000001",
            "http://%65xample.test",
            "http:////example.test",
        ] {
            assert!(validate_origin(invalid).is_err(), "{invalid}");
        }

        let profile = profile("https://example.test/");
        assert!(allowed_url(
            &profile,
            "HTTPS://EXAMPLE.TEST:443/app?q=1#section"
        ));
        for denied in [
            "http://example.test",
            "https://example.test:8443",
            "https://example.test.local",
            "https://example.test.",
            "https://example.test@other.test",
            "https://u:p@example.test",
            "https:u:p@example.test?x=://example.test",
            "https://example.test\\@other.test",
            "https://other.test/https://example.test",
            "https://example.test\n",
        ] {
            assert!(!allowed_url(&profile, denied), "{denied}");
        }
    }

    #[test]
    fn dns_grants_cannot_resolve_to_local_or_tunneled_services() {
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "127.0.0.1",
            "100.64.0.1",
            "169.254.169.254",
            "192.168.0.1",
            "172.31.255.255",
            "192.0.2.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::a",
            "fc00::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
            "2001:db8::1",
        ] {
            assert!(!public_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2606:4700:4700::1111"] {
            assert!(public_address(ip.parse().unwrap()));
        }
    }

    #[tokio::test]
    async fn rejects_invalid_requests_before_dispatch() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let origin = format!("http://{addr}");
        let profile = profile(&origin);
        for task in [
            task(&format!("http://localhost:{}", addr.port()), "POST", ""),
            task(&origin, "CONNECT", ""),
            task(&origin, "GET", "unexpected"),
            task(&origin, "POST", &"x".repeat(MAX_BODY + 1)),
            task(&format!("{origin}/{}", "x".repeat(MAX_URL)), "GET", ""),
        ] {
            tokio::select! {
                result = execute(&profile, &task) => assert_eq!(result.state, OutcomeState::Blocked),
                _ = listener.accept() => panic!("Rejected request reached the server"),
            }
        }
    }

    // Serve only one request. An unintended retry or redirect will lose its
    // listener and fail the observation instead of consuming another fixture.
    async fn accept_request(listener: TcpListener) -> (BufReader<TcpStream>, String) {
        let (socket, _) = listener.accept().await.unwrap();
        drop(listener);
        let mut io = BufReader::new(socket);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(io.read_line(&mut headers).await.unwrap(), 0);
        }
        (io, headers)
    }

    #[tokio::test]
    async fn cancelling_an_inflight_observation_releases_the_socket() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let profile = profile(&origin);
        let task = task(&origin, "GET", "");
        timeout(Duration::from_secs(5), async {
            let mut pending = Box::pin(execute(&profile, &task));
            let mut socket = tokio::select! {
                _ = &mut pending => panic!("Observation finished before a response"),
                (socket, _) = accept_request(listener) => socket,
            };
            drop(pending);
            assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
        })
        .await
        .unwrap();
    }

    async fn exchange(method: &str, body: &str, reply: &[u8]) -> (Outcome, String) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let origin = format!("http://localhost:{port}");
        let profile = profile(&origin);
        let task = task(&format!("{origin}/test?private=query"), method, body);
        let server = async move {
            let (mut io, headers) = accept_request(listener).await;
            let mut sent = vec![0; body.len()];
            io.read_exact(&mut sent).await.unwrap();
            assert_eq!(sent, body.as_bytes());
            io.get_mut().write_all(reply).await.unwrap();
            headers
        };
        timeout(Duration::from_secs(5), async {
            tokio::join!(execute(&profile, &task), server)
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn failed_connection_is_distinct_from_a_lost_or_rejected_response() {
        // Reserve a loopback port without listening so the failure occurs
        // before any request bytes can reach a service.
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
        let origin = format!("http://{}", reserved.local_addr().unwrap());
        let never_sent = execute(&profile(&origin), &task(&origin, "GET", "")).await;
        assert_eq!(never_sent.state, OutcomeState::Error);
        assert_eq!(
            never_sent.data,
            serde_json::json!({"transport":"not_connected"})
        );
        assert_eq!(never_sent.http_status, None);
        assert!(never_sent.stdout.is_empty() && never_sent.stderr.is_empty());

        let (lost, _) = exchange("GET", "", b"").await;
        assert_eq!(lost.state, OutcomeState::Error);
        assert!(lost.data.is_null());
        let (refused, _) = exchange(
            "GET",
            "",
            b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        assert_eq!(refused.state, OutcomeState::Completed);
        assert_eq!(refused.http_status, Some(503));
        assert!(refused.data.is_null());
    }

    #[tokio::test]
    async fn typed_response_secrets_are_masked_in_live_and_recovered_evidence() {
        use crate::{Invocation, Worker};
        use tokio_util::sync::CancellationToken;
        use uuid::Uuid;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::new(
            WorkerProfile {
                identity: "api".into(),
                redact: vec!["867540".into(), "private".into()],
                ..profile(&origin)
            },
            dir.path().into(),
        )
        .unwrap();
        let req = Invocation {
            target_id: Uuid::new_v4(),
            attempt_id: Uuid::new_v4(),
            step_id: "check".into(),
            task: task(&origin, "GET", ""),
            inputs: vec![],
            timeout_ms: 3000,
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let server = async move {
            let (mut io, _) = accept_request(listener).await;
            let body = r#"{"rows":[867540,"priv\u0061te"],"token":"hidden","ok":true}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            io.get_mut().write_all(reply.as_bytes()).await.unwrap();
        };
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                worker.invoke(req.clone(), CancellationToken::new(), Some(tx)),
                server
            )
        })
        .await
        .unwrap();
        let expected =
            serde_json::json!({"rows":["[redacted]","[redacted]"],"token":"[redacted]","ok":true});
        assert_eq!(result.data, expected);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&result.stdout).unwrap(),
            expected
        );
        assert_eq!(rx.recv().await.unwrap().text, result.stdout);
        assert_eq!(worker.receipt(&req).await.unwrap(), Some(result));
    }

    #[tokio::test]
    async fn returns_product_refusal_and_json_without_request_or_header_secrets() {
        let reply = b"HTTP/1.1 409 Conflict\r\nContent-Length: 12\r\nSet-Cookie: session=hidden\r\n\r\n{\"ok\":false}";
        let (result, headers) = exchange("post", r#"{"private":"fixture"}"#, reply).await;
        assert!(headers.starts_with("POST /test?private=query HTTP/1.1"));
        assert!(headers.contains("host: localhost:"));
        assert!(headers.contains("content-type: application/json"));
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.http_status, Some(409));
        assert_eq!(result.stdout, r#"{"ok":false}"#);
        assert_eq!(result.data["ok"], false);
        let evidence = serde_json::to_string(&result).unwrap();
        for secret in ["hidden", "fixture", "query"] {
            assert!(!evidence.contains(secret));
        }
    }

    #[tokio::test]
    async fn observes_redirects_without_following_them() {
        let reply = b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 4\r\n\r\ngone";
        let (result, headers) = exchange("", "", reply).await;
        assert!(headers.starts_with("GET "));
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.http_status, Some(302));
        assert_eq!(result.stdout, "gone");
    }

    #[tokio::test]
    async fn missing_response_preserves_mutation_uncertainty() {
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 30\r\n\r\nincomplete";
        for (method, expected) in [
            ("GET", OutcomeState::Error),
            ("PUT", OutcomeState::Uncertain),
        ] {
            let (result, _) = exchange(method, "", reply).await;
            assert_eq!(result.state, expected);
            assert_eq!(result.http_status, Some(200));
            assert!(result.stdout.is_empty());
            assert!(!result.message.contains("query"));
        }
        let (result, _) = exchange("DELETE", "", b"").await;
        assert_eq!(result.state, OutcomeState::Uncertain);
    }

    #[tokio::test]
    async fn head_does_not_read_the_described_representation() {
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 90000\r\nContent-Encoding: gzip\r\n\r\n";
        let (result, _) = exchange("HEAD", "", reply).await;
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.http_status, Some(200));
        assert!(result.stdout.is_empty());
    }

    #[tokio::test]
    async fn incomplete_or_unreadable_evidence_cannot_pass_a_body_check() {
        let oversized = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10000\r\n{}\r\n1\r\nx\r\n0\r\n\r\n",
            "x".repeat(MAX_BODY)
        );
        for reply in [
            oversized.as_bytes(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 90000\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 1\r\n\r\nx",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n\xff",
        ] {
            let (result, _) = exchange("GET", "", reply).await;
            assert_eq!(result.state, OutcomeState::Error);
            assert_eq!(result.http_status, Some(200));
            assert!(result.stdout.is_empty());
        }
    }
}
