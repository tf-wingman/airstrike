//! Reject missing selectors and accidental defaulted mutations before issuing
//! a durable command. Every write is keyed by actor, HTTP operation and UUID.

use super::{Failure, Result};
use airstrike_model::*;
use airstrike_storage::{Command, Error};
use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, OriginalUri, Request},
    http::{StatusCode, request::Parts},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use uuid::Uuid;

pub(super) struct Key(Uuid, String);

impl<S: Send + Sync> FromRequestParts<S> for Key {
    type Rejection = Failure;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let id = parts.headers.get_all("idempotency-key");
        let mut headers = id.iter();
        let id = headers
            .next()
            .and_then(|h| h.to_str().ok())
            .and_then(|s| Uuid::parse_str(s).ok())
            .filter(|id| !id.is_nil() && headers.next().is_none())
            .ok_or_else(|| {
                Failure(
                    StatusCode::BAD_REQUEST,
                    "invalid_key",
                    "Send one UUID in the Idempotency-Key header".into(),
                )
            })?;
        let uri = parts
            .extensions
            .get::<OriginalUri>()
            .map(|o| &o.0)
            .unwrap_or(&parts.uri);
        Ok(Self(id, format!("{} {}", parts.method, uri.path())))
    }
}

impl Key {
    pub fn command(&self, input: &impl Serialize) -> Result<Command> {
        Ok(Command::new(self.1.clone(), self.0, input)?)
    }
}

pub(super) struct Input<T>(pub T);
trait Fields {
    const REQUIRED: &'static [&'static str];
}
macro_rules! fields {
    ($($ty:ty => [$($field:literal),*]),+ $(,)?)=> {$(
        impl Fields for $ty {const REQUIRED:&'static [&'static str]=&[$($field),*];}
    )+};
}
fields! {
    CreateTarget => ["name"],
    UpdateTarget => ["name","revision","source","source_revision","description","archived"],
    SaveDefinition => ["revision","definition","reason"],
    MatrixPageRequest => ["revision","matrix","offset","limit"],
    ProductCaseQuery => ["revision","offset"],
    MatrixDraftPage => ["definition","query"],
    MatrixProductRequest => ["revision","matrix","default"],
    SaveMatrixCells => ["revision","reason","edits"],
    ChangeMembership => ["access"],
    ProbeRequest => ["host"],
    StartRun => ["scope","digest"],
    LaunchScope => [],
    Control => ["command","revision"],
    SendMessage => ["agent","content"],
    IncidentAction => ["command","revision"],
    ReferenceInput => ["assessment_digest","key","trial_id","attempt_id","verdict","reason"],
}

fn decode<T: Fields + DeserializeOwned>(value: Value) -> Result<Input<T>> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::Invalid("Send a JSON object".into()))?;
    for field in T::REQUIRED {
        if !object.contains_key(*field) {
            return Err(Error::Invalid(format!("Missing field '{field}'")).into());
        }
    }
    for field in ["scope", "definition"] {
        if object.get(field).is_some_and(|v| !v.is_object()) {
            return Err(Error::Invalid(format!("Expected an object for '{field}'")).into());
        }
    }
    // Serde also accepts positional arrays for structs. A preview and its
    // subsequent launch must both use the named row count and slice number.
    if object
        .get("scope")
        .unwrap_or(&value)
        .get("slice")
        .is_some_and(|v| !v.is_null() && !v.is_object())
    {
        return Err(Error::Invalid("Expected an object for 'slice'".into()).into());
    }
    serde_json::from_value(value)
        .map(Input)
        .map_err(|_| Error::Invalid("Check the request fields and their types".into()).into())
}

impl<T: Fields + DeserializeOwned, S: Send + Sync> FromRequest<S> for Input<T> {
    type Rejection = Failure;
    async fn from_request(req: Request, state: &S) -> Result<Self> {
        let Json(StrictJson(value)) =
            Json::<StrictJson>::from_request(req, state)
                .await
                .map_err(|e| {
                    Failure(
                        e.status(),
                        "invalid_json",
                        "Send valid JSON with unique object keys within the 6 MiB limit".into(),
                    )
                })?;
        decode(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn json_ingress_rejects_ambiguous_keys_and_invalid_media() {
        let request = |media: &str, body: &'static str| {
            Request::builder()
                .header("content-type", media)
                .body(axum::body::Body::from(body))
                .unwrap()
        };
        for data in [
            r#"{"scope":{},"digest":"x","dige\u0073t":"y"}"#,
            r#"{"scope":{"host":"one","host":"two"},"digest":"x"}"#,
        ] {
            let result =
                Input::<StartRun>::from_request(request("application/json", data), &()).await;
            assert!(matches!(
                result,
                Err(Failure(StatusCode::UNPROCESSABLE_ENTITY, "invalid_json", _))
            ));
        }
        let data = r#"{"scope":{},"digest":"x"}"#;
        assert!(
            Input::<StartRun>::from_request(request("application/json; charset=utf-8", data), &())
                .await
                .is_ok()
        );
        let invalid = Input::<StartRun>::from_request(request("text/plain", data), &()).await;
        assert!(matches!(
            invalid,
            Err(Failure(StatusCode::UNSUPPORTED_MEDIA_TYPE, _, _))
        ));
    }

    #[test]
    fn preview_and_start_require_named_slice_fields() {
        for (slice, accepted) in [
            (json!([1, 2]), false),
            (json!(null), true),
            (json!({"number":1, "rows":2}), true),
        ] {
            let scope = json!({"slice":slice});
            assert_eq!(decode::<LaunchScope>(scope.clone()).is_ok(), accepted);
            assert_eq!(
                decode::<StartRun>(json!({"scope":scope,"digest":"x"})).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn no_implicit_removal_start_or_empty_definition() {
        assert!(decode::<ChangeMembership>(json!({})).is_err());
        assert!(decode::<ChangeMembership>(json!({"access":null})).is_ok());
        assert!(decode::<Control>(json!({"revision":1})).is_err());
        assert!(decode::<StartRun>(json!({"scope":[],"digest":"old"})).is_err());
        assert!(
            decode::<SaveDefinition>(json!({"revision":1,"definition":[],"reason":"clear"}))
                .is_err()
        );
        assert!(decode::<LaunchScope>(json!([])).is_err());
        assert!(decode::<LaunchScope>(json!({})).is_ok());
    }

    #[tokio::test]
    async fn exactly_one_nonzero_idempotency_key_is_required() {
        let mut parts = Request::builder()
            .uri("/targets")
            .body(())
            .unwrap()
            .into_parts()
            .0;
        assert!(Key::from_request_parts(&mut parts, &()).await.is_err());
        let key = Uuid::new_v4()
            .to_string()
            .parse::<axum::http::HeaderValue>()
            .unwrap();
        parts.headers.append("idempotency-key", key.clone());
        assert!(Key::from_request_parts(&mut parts, &()).await.is_ok());
        parts.headers.append("idempotency-key", key);
        assert!(Key::from_request_parts(&mut parts, &()).await.is_err());
    }
}
