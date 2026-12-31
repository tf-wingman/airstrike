//! Manual starts and user-enabled schedule occurrences share one durable claim.
//! An already claimed request cannot repeat its product actions.

use super::{
    Selection,
    freeze::Frozen,
    queries::{self, Run},
    worker::Job,
};
use crate::{App, Error, Result};
use airstrike_executor::Start;
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::types::Json as DbJson;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manual {
    base: String,
    // A precondition on the server's snapshot. Never a revision to check out.
    expected_source_revision: Option<String>,
    request_id: Option<Uuid>,
    purpose: String,
    targets: Vec<String>,
    selected: Vec<airstrike_executor::Selection>,
}

enum Origin<'a> {
    User {
        request_id: Option<Uuid>,
        base: &'a str,
        expected_source: Option<&'a str>,
    },
    Schedule {
        id: Uuid,
        name: &'a str,
        due: DateTime<Utc>,
    },
}

pub(super) async fn manual(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Json(body): Json<Manual>,
) -> Result<Json<Run>> {
    let origin = Origin::User {
        request_id: body.request_id,
        base: &body.base,
        expected_source: body.expected_source_revision.as_deref(),
    };
    let selection = Selection {
        purpose: body.purpose,
        targets: body.targets,
        selected: body.selected,
    };
    let id = enqueue(&app, project, &selection, origin).await?;
    Ok(Json(queries::lookup(&app, project, id).await?))
}

pub(crate) async fn start_scheduled(
    app: &App,
    project_id: Uuid,
    selection: Selection,
    schedule_id: Uuid,
    schedule_name: &str,
    due: DateTime<Utc>,
) -> Result<()> {
    let origin = Origin::Schedule {
        id: schedule_id,
        name: schedule_name,
        due,
    };
    enqueue(app, project_id, &selection, origin).await?;
    Ok(())
}

async fn enqueue(
    app: &App,
    project: Uuid,
    selection: &Selection,
    origin: Origin<'_>,
) -> Result<Uuid> {
    let (request, base, expected_source, schedule, due, trigger) = match origin {
        Origin::User {
            request_id,
            base,
            expected_source,
        } => (
            request_id,
            Some(base),
            expected_source,
            None,
            None,
            app.user.clone(),
        ),
        Origin::Schedule { id, name, due } => (
            None,
            None,
            None,
            Some(id),
            Some(due),
            format!("Schedule {name} · {id}"),
        ),
    };

    // A replay can occur after the test repository has advanced. Match it to
    // the original accepted inputs before looking at the new HEAD.
    let existing = || async {
        let row = sqlx::query_as::<_, (Uuid, String, String, DbJson<Selection>)>(
            "SELECT id,test_revision,source_revision,selection FROM execution.run
             WHERE account_id=$1 AND project_id=$2 AND (request_id=$3 OR (schedule_id=$4 AND due_at=$5))",
        ).bind(app.account_id).bind(project).bind(request).bind(schedule).bind(due)
        .fetch_optional(&app.db).await?;
        if let Some((id, revision, source, saved)) = row {
            if saved.0 != *selection
                || base.is_some_and(|b| b != revision)
                || expected_source.is_some_and(|s| s != source)
            {
                return Err(Error::conflict(
                    "This start request already has a different selection or revision.",
                ));
            }
            return Ok(Some(id));
        }
        Ok(None)
    };
    if let Some(id) = existing().await? {
        return Ok(id);
    }

    let product = app.project(project).await?;
    let id = Uuid::now_v7();
    let frozen = Frozen::capture(app, &product, id, selection, base, trigger).await?;
    if expected_source.is_some_and(|s| s != frozen.campaign.source_revision) {
        return Err(Error::conflict(
            "The product source changed. Reload and review the new revision before starting a run.",
        ));
    }

    let mut tx = app.db.begin().await?;
    if let (Some(schedule), Some(due)) = (schedule, due) {
        // A pause or edit during a long snapshot must still stop this start.
        sqlx::query(
            "SELECT id FROM scheduling.schedule
             WHERE account_id=$1 AND project_id=$2 AND id=$3 AND next_run=$4 AND enabled
               AND lease_until IS NOT NULL AND deleted_at IS NULL AND selection=$5 FOR SHARE",
        )
        .bind(app.account_id)
        .bind(project)
        .bind(schedule)
        .bind(due)
        .bind(DbJson(selection))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::conflict("This schedule is no longer due."))?;
    }
    let inserted=sqlx::query(
        "INSERT INTO execution.run (id,account_id,project_id,schedule_id,due_at,request_id,trigger_name,
             source_revision,test_revision,selection,frozen,status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'queued') ON CONFLICT DO NOTHING",
    )
    .bind(id).bind(app.account_id).bind(project).bind(schedule).bind(due).bind(request)
    .bind(&frozen.meta.trigger).bind(&frozen.campaign.source_revision).bind(&frozen.campaign.test_revision)
    .bind(DbJson(selection)).bind(DbJson(&frozen)).execute(&mut *tx).await?;
    tx.commit().await?;
    if inserted.rows_affected() == 0 {
        return existing()
            .await?
            .ok_or_else(|| Error::conflict("Run already claimed."));
    }
    Job {
        id,
        project,
        generation: 0,
    }
    .launch(app.clone(), Start::New, None);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_start_does_not_accept_commands_builds_or_scheduling_authority() {
        let body = json!({
            "request_id":Uuid::new_v4(),"base":"test_revision","purpose":"pr",
            "targets":["local"],"selected":[{"case_id":"read","variant_id":"guest"}]
        });
        assert!(serde_json::from_value::<Manual>(body.clone()).is_ok());
        for key in [
            "command",
            "build",
            "schedule_id",
            "source_revision",
            "preparation",
            "authorized",
        ] {
            let mut forged = body.clone();
            forged[key] = json!("override");
            assert!(serde_json::from_value::<Manual>(forged).is_err());
        }
    }
}
