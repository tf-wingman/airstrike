//! Claim a single due occurrence, then use the same campaign path as Run now.

use super::clock;
use crate::{
    App,
    runs::{self, Selection},
};
use chrono::{DateTime, Utc};
use std::time::Duration;
use tokio::time::{self, MissedTickBehavior};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Due {
    id: Uuid,
    project_id: Uuid,
    name: String,
    #[sqlx(json)]
    selection: Selection,
    cron: String,
    timezone: String,
    next_run: DateTime<Utc>,
    lease_until: DateTime<Utc>,
}

/// Run in the server process. An empty database has no enabled schedules.
pub async fn start(app: App) -> anyhow::Result<()> {
    tokio::spawn(async move {
        let mut interval = time::interval(Duration::from_secs(10));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        while !app.db.is_closed() {
            interval.tick().await;
            loop {
                match dispatch_one(&app).await {
                    Ok(true) => continue,
                    Ok(false) => break,
                    Err(_) => {
                        tracing::warn!("Could not process the schedule queue. Will retry.");
                        break;
                    }
                }
            }
        }
    });
    Ok(())
}

async fn dispatch_one(app: &App) -> Result<bool, sqlx::Error> {
    // Keep the occurrence key unchanged until start returns. A crashed process loses
    // its lease and the unique (schedule_id, due_at) on the run prevents a second start.
    let Some(due) = sqlx::query_as::<_, Due>(
        "WITH candidate AS (
             SELECT id FROM scheduling.schedule
             WHERE account_id=$1 AND enabled AND next_run <= now()
               AND (lease_until IS NULL OR lease_until <= now())
             ORDER BY next_run, id LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         UPDATE scheduling.schedule AS s
         SET lease_until=now()+interval '5 minutes', updated_at=now()
         FROM candidate WHERE s.id=candidate.id
         RETURNING s.id, project_id, name, selection, cron, timezone, next_run, lease_until",
    )
    .bind(app.account_id)
    .fetch_optional(&app.db)
    .await?
    else {
        return Ok(false);
    };

    let started = runs::start_scheduled(
        app,
        due.project_id,
        due.selection,
        due.id,
        &due.name,
        due.next_run,
    )
    .await;

    // After downtime, run the outstanding occurrence once. Do not replay a burst of
    // missed runs. A user edit clears the lease and must win over this completion.
    let mut error = started.err().map(|e| e.to_string()).unwrap_or_default();
    let next = clock::next(&due.cron, &due.timezone, due.next_run.max(Utc::now()))
        .map_err(|reason| error = format!("Schedule paused. {reason} {error}"))
        .ok();
    sqlx::query(
        "UPDATE scheduling.schedule
         SET enabled=$5, next_run=$6, lease_until=NULL, last_error=$7, updated_at=now()
         WHERE account_id=$1 AND id=$2 AND next_run=$3 AND lease_until=$4",
    )
    .bind(app.account_id)
    .bind(due.id)
    .bind(due.next_run)
    .bind(due.lease_until)
    .bind(next.is_some())
    .bind(next)
    .bind(error.chars().take(512).collect::<String>())
    .execute(&app.db)
    .await?;
    Ok(true)
}
