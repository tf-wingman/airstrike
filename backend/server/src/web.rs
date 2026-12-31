//! The built web client uses fragment routes. Serve only a snapshot of the
//! public build, never an arbitrary path supplied by a browser.

use crate::auth::Auth;
use anyhow::{Result, ensure};
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, header},
    response::IntoResponse,
    routing::get,
};
use std::{fs, path::Path, sync::Arc, time::Duration};
use tower_http::{cors::CorsLayer, set_header::SetResponseHeaderLayer};

/// An installation can also serve the client from a separate static host.
pub fn cors(origins: &[String]) -> Result<CorsLayer> {
    let list = origins
        .iter()
        .map(|origin| origin.parse())
        .collect::<std::result::Result<Vec<HeaderValue>, _>>()?;
    Ok(CorsLayer::new()
        .allow_origin(list)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::PUT])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::HeaderName::from_static("idempotency-key"),
        ])
        .max_age(Duration::from_secs(600)))
}

fn content_type(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1 {
        "js" => Some("text/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "woff2" => Some("font/woff2"),
        "txt" => Some("text/plain; charset=utf-8"),
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        _ => None,
    }
}

fn read(path: &Path, budget: &mut u64) -> Result<Bytes> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= *budget,
        "Web assets must be regular files totaling at most 64 MiB"
    );
    let bytes = fs::read(path)?;
    *budget = budget
        .checked_sub(bytes.len() as u64)
        .ok_or_else(|| anyhow::anyhow!("Web build too large"))?;
    Ok(bytes.into())
}

pub fn bundle(directory: &Path) -> Result<Router<Arc<Auth>>> {
    let mut budget = 64 * 1024 * 1024;
    let html = read(&directory.join("index.html"), &mut budget)?;
    let index = get(move || async move { axum::response::Html(html) });
    let mut router = Router::new()
        .route("/", index.clone())
        .route("/index.html", index);
    let settings = directory.join("airstrike.json");
    let data = if settings.try_exists()? {
        read(&settings, &mut budget)?
    } else {
        Bytes::from_static(br#"{"apiOrigin":""}"#)
    };
    router = router.route(
        "/airstrike.json",
        get(
            move |State(auth): State<Arc<Auth>>, headers: HeaderMap| async move {
                let mut response =
                    ([(header::CONTENT_TYPE, "application/json")], data).into_response();
                if auth.open_principal(&headers).is_some() {
                    response
                        .headers_mut()
                        .insert("x-airstrike-access", HeaderValue::from_static("open"));
                }
                response
            },
        ),
    );
    for folder in ["assets", "licenses"] {
        let parent = directory.join(folder);
        if !parent.try_exists()? {
            continue;
        }
        ensure!(
            fs::symlink_metadata(&parent)?.is_dir(),
            "Expected a web build directory"
        );
        for file in fs::read_dir(&parent)? {
            let file = file?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            {
                continue;
            }
            let Some(mime) = content_type(&name) else {
                continue;
            };
            let bytes = read(&file.path(), &mut budget)?;
            router = router.route(
                &format!("/{folder}/{name}"),
                get(move || async move { ([(header::CONTENT_TYPE, mime)], bytes) }),
            );
        }
    }
    Ok(router
        .layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static(
            "default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; form-action 'none'")))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL,HeaderValue::from_static("no-cache"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Principal;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn settings_and_assets_are_public_but_other_files_are_not() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("assets"))?;
        for file in [
            "index.html",
            "airstrike.json",
            "assets/index.js",
            "secret.txt",
            "assets/.env",
            "assets/internal.map",
        ] {
            fs::write(root.join(file), "public")?;
        }
        let (user, _) = Principal::issue("Operator".into(), true);
        let app: Router = bundle(root)?.with_state(Arc::new(Auth::new(&[user])?));
        for path in [
            "/",
            "/index.html",
            "/airstrike.json",
            "/assets/index.js",
            "/assets/.env",
            "/assets/internal.map",
            "/secret.txt",
            "/api/v1/private",
        ] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty())?)
                .await?;
            assert_eq!(
                response.status(),
                if matches!(
                    path,
                    "/" | "/index.html" | "/airstrike.json" | "/assets/index.js"
                ) {
                    StatusCode::OK
                } else {
                    StatusCode::NOT_FOUND
                }
            );
            assert!(!response.headers().contains_key("x-airstrike-access"));
        }
        Ok(())
    }

    #[tokio::test]
    async fn advertise_open_access_only_for_matching_requests() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("index.html"), "app")?;
        let (mut user, _) = Principal::issue("Operator".into(), true);
        user.open_access = vec!["http://localhost:8484".into()];
        let app: Router = bundle(temp.path())?.with_state(Arc::new(Auth::new(&[user])?));
        for (host, expected) in [("localhost:8484", Some("open")), ("localhost:8485", None)] {
            let response = app
                .clone()
                .oneshot(
                    Request::get("/airstrike.json")
                        .header(header::HOST, host)
                        .body(Body::empty())?,
                )
                .await?;
            assert_eq!(
                response
                    .headers()
                    .get("x-airstrike-access")
                    .map(|v| v.to_str().unwrap()),
                expected
            );
            assert_eq!(
                axum::body::to_bytes(response.into_body(), 128).await?,
                r#"{"apiOrigin":""}"#
            );
        }
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn never_publish_a_symlinked_asset() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let index = temp.path().join("index.html");
        fs::write(&index, "test")?;
        fs::create_dir(temp.path().join("assets"))?;
        std::os::unix::fs::symlink(index, temp.path().join("assets/app.js"))?;
        assert!(bundle(temp.path()).is_err());
        Ok(())
    }
}
