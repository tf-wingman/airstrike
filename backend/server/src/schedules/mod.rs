//! User-managed cron schedules. Changes affect future starts only.

mod clock;
mod worker;

pub use worker::start;

use crate::{
    App, Error, Result,
    runs::{self, Selection},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/projects/{id}/schedules", get(list).post(create))
        .route(
            "/api/projects/{id}/schedules/{sid}",
            put(edit).delete(remove),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
    selection: Selection,
    cron: String,
    timezone: String,
    enabled: bool,
}

#[derive(Serialize, sqlx::FromRow)]
struct Schedule {
    id: Uuid,
    name: String,
    #[sqlx(json)]
    selection: Selection,
    cron: String,
    timezone: String,
    enabled: bool,
    next_run: Option<DateTime<Utc>>,
    last_error: String,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Revision {
    updated_at: DateTime<Utc>,
}

fn stale() -> Error {
    Error::conflict("The schedule changed or was removed. Refresh schedules before editing.")
}

impl Input {
    fn prepare(&mut self, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>> {
        self.name = self.name.trim().to_owned();
        if !(1..=128).contains(&self.name.chars().count()) || self.name.contains(char::is_control) {
            return Err(Error::bad(
                "Use a schedule name of 1 to 128 printable characters.",
            ));
        }
        self.cron = self.cron.split_whitespace().collect::<Vec<_>>().join(" ");
        self.timezone = self.timezone.trim().to_owned();
        let first = clock::next(&self.cron, &self.timezone, now).map_err(Error::bad)?;
        Ok(self.enabled.then_some(first))
    }
}

async fn list(State(app): State<App>, Path(project): Path<Uuid>) -> Result<Json<Vec<Schedule>>> {
    // The user can still pause or remove a schedule if the target checkout has disappeared.
    let rows = sqlx::query_as(
        "SELECT id, name, selection, cron, timezone, enabled, next_run, last_error, updated_at
         FROM scheduling.schedule
         WHERE account_id=$1 AND project_id=$2 AND deleted_at IS NULL ORDER BY id",
    )
    .bind(app.account_id)
    .bind(project)
    .fetch_all(&app.db)
    .await?;
    Ok(Json(rows))
}

async fn create(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Json(mut input): Json<Input>,
) -> Result<Json<Schedule>> {
    let next = input.prepare(Utc::now())?;
    runs::validate_selection(&app, project, &input.selection).await?;
    let row = sqlx::query_as(
        "INSERT INTO scheduling.schedule
         (account_id, project_id, name, selection, cron, timezone, enabled, next_run)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
         RETURNING id, name, selection, cron, timezone, enabled, next_run, last_error, updated_at",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(input.name)
    .bind(sqlx::types::Json(input.selection))
    .bind(input.cron)
    .bind(input.timezone)
    .bind(input.enabled)
    .bind(next)
    .fetch_one(&app.db)
    .await?;
    Ok(Json(row))
}

async fn edit(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Query(base): Query<Revision>,
    Json(mut input): Json<Input>,
) -> Result<Json<Schedule>> {
    let next = input.prepare(Utc::now())?;
    if input.enabled {
        runs::validate_selection(&app, project, &input.selection).await?;
    } else {
        // A missing target must never prevent the owner from pausing the schedule.
        input.selection.validate()?;
    }
    let row = sqlx::query_as(
        "UPDATE scheduling.schedule
         SET name=$4, selection=$5, cron=$6, timezone=$7, enabled=$8,
             next_run=$9, last_error='', lease_until=NULL, updated_at=now()
         WHERE account_id=$1 AND project_id=$2 AND id=$3 AND deleted_at IS NULL AND updated_at=$10
         RETURNING id, name, selection, cron, timezone, enabled, next_run, last_error, updated_at",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .bind(input.name)
    .bind(sqlx::types::Json(input.selection))
    .bind(input.cron)
    .bind(input.timezone)
    .bind(input.enabled)
    .bind(next)
    .bind(base.updated_at)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(stale)?;
    Ok(Json(row))
}

async fn remove(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Query(base): Query<Revision>,
) -> Result<Json<Value>> {
    let result = sqlx::query(
        "UPDATE scheduling.schedule
         SET enabled=false, next_run=NULL, lease_until=NULL, deleted_at=now(), updated_at=now()
         WHERE account_id=$1 AND project_id=$2 AND id=$3 AND deleted_at IS NULL AND updated_at=$4",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .bind(base.updated_at)
    .execute(&app.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(stale());
    }
    Ok(Json(json!({"deleted":true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({
            "name": "  Daily check ",
            "selection": {
                "purpose":"broader",
                "targets":["local"],
                "selected":[{"case_id":"rename","variant_id":"editor"}]
            },
            "cron": "0  2 *  * *",
            "timezone":" UTC ",
            "enabled":true
        })
    }

    #[test]
    fn pause_clears_the_next_trigger_and_resume_calculates_a_fresh_one() {
        let mut value: Input = serde_json::from_value(input()).unwrap();
        let first = "2027-01-01T00:00:00Z".parse().unwrap();
        let later = "2027-01-02T08:00:00Z".parse().unwrap();
        let expected = "2027-01-03T02:00:00Z".parse().unwrap();
        assert_eq!(
            value.prepare(first).unwrap(),
            Some("2027-01-01T02:00:00Z".parse().unwrap())
        );
        assert_eq!(value.name, "Daily check");
        assert_eq!(value.cron, "0 2 * * *");
        value.enabled = false;
        assert_eq!(value.prepare(first).unwrap(), None);
        value.enabled = true;
        assert_eq!(value.prepare(later).unwrap(), Some(expected));
    }

    #[test]
    fn rejects_client_trigger_times_and_invalid_names() {
        let mut forged = input();
        forged["next_run"] = json!("2026-01-01T00:00:00Z");
        assert!(serde_json::from_value::<Input>(forged).is_err());
        for name in [" ".into(), "Do\nnot".into(), "i".repeat(129)] {
            let mut value: Input = serde_json::from_value(input()).unwrap();
            value.name = name;
            assert!(value.prepare(Utc::now()).is_err());
        }
    }
}
