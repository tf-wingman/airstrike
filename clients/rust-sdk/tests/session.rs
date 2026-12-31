mod support;

use airstrike_sdk::{Client, model::CreateTarget, validate_url};
use support::{ok, server};
use uuid::Uuid;

#[test]
fn credentials_are_kept_out_of_urls_and_diagnostics() {
    for url in [
        "http://localhost:8484",
        "http://[::1]:8484",
        "https://example.org/airstrike/",
    ] {
        let client = Client::new(url, "sensitive").unwrap();
        assert!(!format!("{client:?}").contains("sensitive"));
    }
    for url in [
        "http://example.org",
        "http://localhost.example.org",
        "http://127.0.0.1@sensitive.example.org",
        "https://sensitive@example.org",
        "https://example.org?sensitive",
        "https://example.org/#sensitive",
        "file:///sensitive",
    ] {
        assert!(validate_url(url).is_err());
        let error = Client::new(url, "sensitive").unwrap_err();
        assert!(!format!("{error:?} {error}").contains("sensitive"));
    }
}

#[tokio::test]
async fn shared_sessions_omit_bearers_and_keep_write_receipts_and_errors() {
    let (url, requests) = server([ok("{}"), "HTTP/1.1 401 Unauthorized\r\n\r\n".into()]).await;
    let client = Client::open(&url).unwrap();
    assert!(!client.has_credentials());
    assert!(Client::new(&url, "").is_err());
    assert!(Client::open("http://external.example").is_err());
    client
        .create_target(&CreateTarget::default())
        .await
        .unwrap();
    let error = client.me().await.unwrap_err();
    assert!(error.is_unauthorized());
    assert_eq!(error.message(), "Unauthorized");
    let requests = requests.await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| !request.headers.contains_key("authorization"))
    );
    assert!(requests[0].headers.contains_key("idempotency-key"));
}

#[tokio::test]
async fn authenticate_and_replay_only_the_requested_write() {
    let (url, requests) =
        server([ok(r#"{"name":"Ada"}"#), String::new(), ok("{}"), ok("{}")]).await;
    let client = Client::new(&format!("{url}/subpath/"), "sensitive").unwrap();
    assert_eq!(client.me().await.unwrap().name, "Ada");
    let target = CreateTarget {
        name: "demo".into(),
        ..Default::default()
    };
    let error = client.create_target(&target).await.unwrap_err();
    assert!(error.is_uncertain());
    let key = error.request_key().unwrap();
    client.with_key(key).create_target(&target).await.unwrap();
    client.create_target(&target).await.unwrap();

    let requests = requests.await.unwrap();
    assert_eq!(requests[0].line, "GET /subpath/api/v1/me HTTP/1.1");
    assert_eq!(requests[0].headers["authorization"], "Bearer sensitive");
    assert!(!requests[0].headers.contains_key("idempotency-key"));
    assert_eq!(requests[1].line, "POST /subpath/api/v1/targets HTTP/1.1");
    assert_eq!(requests[1].body, serde_json::to_string(&target).unwrap());
    assert_eq!(requests[1].body, requests[2].body);
    let sent_key = |i: usize| Uuid::parse_str(&requests[i].headers["idempotency-key"]).unwrap();
    assert_eq!(sent_key(1), key);
    assert_eq!(sent_key(2), key);
    assert_ne!(sent_key(3), key);
}

#[tokio::test]
async fn never_follow_redirects_or_render_html_errors() {
    let (url, _) = server([
        "HTTP/1.1 302 Found\r\nLocation: /redirect\r\nContent-Length: 0\r\n\r\n".into(),
        "HTTP/1.1 401 Unauthorized\r\n\r\n<html>private</html>".into(),
        "HTTP/1.1 403 Forbidden\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url, "sensitive").unwrap();
    assert_eq!(client.me().await.unwrap_err().status(), Some(302));
    let error = client.me().await.unwrap_err();
    assert!(error.is_unauthorized());
    assert!(!format!("{error:?}").contains("private"));
    assert!(client.me().await.unwrap_err().is_forbidden());
}

#[tokio::test]
async fn rejected_unknown_and_corrupt_write_outcomes_are_distinct() {
    let (url, _) = server([
        "HTTP/1.1 409 Conflict\r\n\r\n{\"code\":\"stale\",\"message\":\"sensitive\\u001b[2J\"}"
            .into(),
        "HTTP/1.1 502 Bad Gateway\r\n\r\n".into(),
        ok("not JSON"),
        "HTTP/1.1 200 OK\r\nContent-Length: 80000000\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url, "sensitive").unwrap();
    let target = CreateTarget::default();
    let error = client.create_target(&target).await.unwrap_err();
    assert_eq!(error.code(), "stale");
    assert!(error.is_conflict() && !error.is_uncertain());
    assert_eq!(error.message(), "[redacted]�[2J");
    for code in ["http_502", "protocol", "response_size"] {
        let error = client.create_target(&target).await.unwrap_err();
        assert_eq!(error.code(), code);
        assert!(error.is_uncertain());
        assert!(error.request_key().is_some());
    }
}

#[tokio::test]
async fn rejected_writes_keep_status_when_a_gateway_corrupts_the_body() {
    let (url, _) = server([
        "HTTP/1.1 409 Conflict\r\nContent-Length: 50000\r\n\r\n".into(),
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 9\r\n\r\nx".into(),
        "HTTP/1.1 303 See Other\r\nLocation: /login\r\nContent-Length: 0\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url.replace("127.0.0.1", "localhost"), "private").unwrap();
    let target = CreateTarget::default();
    let conflict = client.create_target(&target).await.unwrap_err();
    assert!(conflict.is_conflict() && !conflict.is_uncertain());
    let denied = client.create_target(&target).await.unwrap_err();
    assert!(denied.is_unauthorized() && !denied.is_uncertain());
    let redirected = client.create_target(&target).await.unwrap_err();
    assert_eq!(redirected.status(), Some(303));
    assert!(redirected.is_uncertain());
}

#[test]
fn pre_login_origin_matches_the_normalized_http_destination() {
    for (input, expected) in [
        ("HTTPS://Example.Org:443/gateway/", "https://example.org"),
        ("http://[::1]:8484/subpath", "http://[::1]:8484"),
        ("http://127.1:8484", "http://127.0.0.1:8484"),
    ] {
        let validated = validate_url(input).unwrap();
        assert_eq!(validated.origin().ascii_serialization(), expected);
        let client = Client::new(input, "test").unwrap();
        assert_eq!(validated.as_str().trim_end_matches('/'), client.base_url());
    }
}
