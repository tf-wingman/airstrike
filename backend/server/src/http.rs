//! Local workstation API. Verify the HTTP host independently of the TCP bind address.
use crate::{App, Error, routes};
use axum::{
    Router,
    extract::{ConnectInfo, DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, Method, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use std::net::{SocketAddr, SocketAddrV4};
use tower_http::services::ServeDir;

fn local(host: &str) -> bool {
    host.parse::<Authority>().is_ok_and(|a| {
        !host.contains('@') && matches!(a.host(), "127.0.0.1" | "localhost" | "[::1]")
    })
}

fn allowed(headers: &HeaderMap, method: &Method, lan: Option<&str>) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .filter(|h| match lan {
            Some(address) => *h == address,
            None => local(h),
        })
    else {
        return false;
    };
    if let Some(origin) = headers.get(header::ORIGIN)
        && origin.to_str().ok().and_then(|v| v.strip_prefix("http://")) != Some(host)
    {
        return false;
    }
    if matches!(*method, Method::GET | Method::HEAD) {
        return true;
    }
    headers.get("x-airstrike").is_some_and(|value| value == "1")
}

async fn workspace_only(
    State(lan): State<Option<String>>,
    request: Request,
    next: Next,
) -> Response {
    if lan.is_some()
        && !matches!(
            request.extensions().get::<ConnectInfo<SocketAddr>>(),
            Some(ConnectInfo(SocketAddr::V4(peer))) if peer.ip().is_private()
        )
    {
        return Error::forbidden("Use the private network to open this workspace.").into_response();
    }
    if !allowed(request.headers(), request.method(), lan.as_deref()) {
        return Error::forbidden("Open AirStrike at its configured address to make this request.")
            .into_response();
    }
    let api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // Report routes can supply a stricter sandbox policy of their own.
    headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
    if api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

pub fn workspace(app: App) -> Router {
    router(app, None)
}

pub fn lan_workspace(app: App, address: SocketAddrV4) -> Router {
    router(app, Some(address.to_string()))
}

fn router(app: App, lan: Option<String>) -> Router {
    let frontend = ServeDir::new(app.root.join("frontend/dist"));
    routes()
        .route(
            "/api/health",
            get(|| async { axum::Json(serde_json::json!({"ready":true})) }),
        )
        .route(
            "/api/{*rest}",
            get(|| async { Error::not_found("Unknown API path.") }),
        )
        .fallback_service(frontend)
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(lan, workspace_only))
        .with_state(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_write_needs_a_local_request() {
        let allowed = |headers: &HeaderMap, method: &Method| allowed(headers, method, None);
        let mut headers = HeaderMap::new();
        assert!(!allowed(&headers, &Method::GET));
        headers.insert(header::HOST, "localhost:8711".parse().unwrap());
        assert!(allowed(&headers, &Method::GET));
        assert!(!allowed(&headers, &Method::POST));
        headers.insert("x-airstrike", "1".parse().unwrap());
        assert!(allowed(&headers, &Method::POST));
        headers.insert(header::ORIGIN, "http://localhost:8711".parse().unwrap());
        assert!(allowed(&headers, &Method::PATCH));
        headers.insert(header::ORIGIN, "http://localhost:9123".parse().unwrap());
        assert!(!allowed(&headers, &Method::DELETE));
        headers.remove(header::ORIGIN);
        headers.insert(header::HOST, "localhost.example.org".parse().unwrap());
        assert!(!allowed(&headers, &Method::GET));
    }

    #[tokio::test]
    async fn lan_requests_need_a_private_peer_and_the_bound_host_and_origin() {
        use axum::{body::Body, http::StatusCode, routing::post};
        use tower::ServiceExt;
        let host = "192.168.2.10:8711";
        let app = Router::new().route("/", post(|| async { "ok" })).layer(
            middleware::from_fn_with_state(Some(host.to_owned()), workspace_only),
        );
        let write = |peer: &str, authority: &str, origin: &str, marker: &str| {
            let mut request = Request::post("/")
                .header(header::HOST, authority)
                .header(header::ORIGIN, origin)
                .header("x-airstrike", marker)
                .body(Body::empty())
                .unwrap();
            request
                .extensions_mut()
                .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            app.clone().oneshot(request)
        };
        let peer = "192.168.2.20:5555";
        let origin = "http://192.168.2.10:8711";
        assert_eq!(
            write(peer, host, origin, "1").await.unwrap().status(),
            StatusCode::OK
        );
        for response in [
            write(peer, host, "http://localhost:8711", "1"),
            write(peer, host, origin, ""),
            write(peer, "localhost:8711", "http://localhost:8711", "1"),
            write("203.0.113.2:5555", host, origin, "1"),
        ] {
            assert_eq!(response.await.unwrap().status(), StatusCode::FORBIDDEN);
        }
    }
}
