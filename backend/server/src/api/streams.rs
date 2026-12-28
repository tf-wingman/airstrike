//! Log and event cursors are scoped to one Target. During long polling,
//! authorization is rechecked on each query without holding a connection.
use super::Result;
use crate::service::Service;
use airstrike_model::{EventPage, LogPage, Me};
use airstrike_storage::Error;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::Deserialize;
use tokio::time::{Duration, Instant, sleep_until};
use uuid::Uuid;

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/targets/{target}/events", get(events))
        .route("/targets/{target}/runs/{run}/logs", get(logs))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventCursor {
    #[serde(default)]
    tail: bool,
    after: Option<i64>,
    limit: Option<i32>,
    wait_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogCursor {
    #[serde(default)]
    after: i64,
    #[serde(default = "page_size")]
    limit: i32,
    job_id: Option<Uuid>,
    attempt_id: Option<Uuid>,
}

fn page_size() -> i32 {
    100
}

async fn events(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path(id): Path<Uuid>,
    Query(cursor): Query<EventCursor>,
) -> Result<Json<EventPage>> {
    let scope = server.store.scope(me.id, id);
    if cursor.tail {
        if cursor.wait_ms.is_some() || cursor.after.is_some() || cursor.limit.is_some() {
            return Err(Error::Invalid(
                "Use tail=true on its own to read the current cursor".into(),
            )
            .into());
        }
        return Ok(Json(EventPage {
            entries: vec![],
            next: scope.event_cursor().await?,
            more: false,
        }));
    }
    let wait_ms = cursor.wait_ms.unwrap_or_default();
    if wait_ms > 25000 {
        return Err(Error::Invalid("Use wait_ms from 0 to 25000".into()).into());
    }
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let after = cursor.after.unwrap_or_default();
    let limit = cursor.limit.unwrap_or_else(page_size);
    let mut delay = Duration::from_millis(150);
    loop {
        let page = scope.events(after, limit).await?;
        if !page.entries.is_empty() || Instant::now() >= deadline {
            return Ok(Json(page));
        }
        sleep_until(deadline.min(Instant::now() + delay)).await;
        delay = (delay * 2).min(Duration::from_millis(900));
    }
}

async fn logs(
    State(server): State<Service>,
    Extension(me): Extension<Me>,
    Path((id, run)): Path<(Uuid, Uuid)>,
    Query(cursor): Query<LogCursor>,
) -> Result<Json<LogPage>> {
    let scope = server.store.scope(me.id, id);
    Ok(Json(
        scope
            .logs(
                run,
                cursor.job_id,
                cursor.attempt_id,
                cursor.after,
                cursor.limit,
            )
            .await?,
    ))
}
