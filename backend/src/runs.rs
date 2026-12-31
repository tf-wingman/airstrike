use super::{App, Error, Result, catalog::Case, executor, invalid};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Instant;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    request_id: Uuid,
    cases: Vec<String>,
    assignments: Vec<String>,
}

pub async fn launch(
    State(app): State<App>,
    Json(selection): Json<Selection>,
) -> Result<Json<Value>> {
    let _lock = app.planning.lock().await;
    let inventory = app.catalog.inventory(&app.db).await?;
    let params = json!({"cases":selection.cases,"assignments":selection.assignments});
    let previous: Option<(Uuid, Value)> = sqlx::query_as(
        "SELECT id,selection FROM testing.run WHERE target_key=$1 AND request_id=$2",
    )
    .bind(&inventory.key)
    .bind(selection.request_id)
    .fetch_optional(&app.db)
    .await?;
    if let Some((id, original)) = previous {
        if original != params {
            return Err(invalid(
                "This request was already used for a different selection.",
            ));
        }
        return Ok(Json(json!({"id":id})));
    }
    let plan = inventory
        .plan(&selection.cases, &selection.assignments)
        .map_err(invalid)?;
    let mut tx = app.db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO testing.run (target_key,request_id,selection) VALUES ($1,$2,$3)
         ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(&inventory.key)
    .bind(selection.request_id)
    .bind(params)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error(StatusCode::CONFLICT, "A run is already in progress."))?;
    let mut jobs = Vec::new();
    for (test, host) in plan {
        let result_id = sqlx::query_scalar(
            "INSERT INTO testing.result (run_id,test,host) VALUES ($1,$2,$3) RETURNING id",
        )
        .bind(id)
        .bind(json!(test))
        .bind(json!(host))
        .fetch_one(&mut *tx)
        .await?;
        jobs.push((result_id, test, host.key));
    }
    tx.commit().await?;
    tokio::spawn(run(app.clone(), id, jobs));
    Ok(Json(json!({"id":id})))
}

async fn run(app: App, id: Uuid, jobs: Vec<(Uuid, Case, String)>) {
    for (result_id, test, host) in jobs {
        if let Err(error) = check(&app, result_id, test, host).await {
            eprintln!("Result storage failed: {error}");
            break;
        }
    }
    if let Err(error) = finish(&app.db, Some(id)).await {
        eprintln!("Could not finish run: {error}");
    }
}

async fn check(app: &App, id: Uuid, test: Case, host: String) -> sqlx::Result<()> {
    sqlx::query("UPDATE testing.result SET status='running',updated_at=now() WHERE id=$1")
        .bind(id)
        .execute(&app.db)
        .await?;
    let start = Instant::now();
    let observed = if app.catalog.unchanged() {
        let resource = test.resource.as_ref().expect("planned resource");
        let binding = format!("{}@{}", test.key, resource.key);
        executor::execute(&app.catalog.directory, &binding, &host, test.timeout).await
    } else {
        executor::Observation::blocked("The target files changed. Restart AirStrike to load them.")
    };
    sqlx::query(
        "UPDATE testing.result SET status=$2,summary=$3,evidence=$4,revision=$5,
                 duration_ms=$6,updated_at=now() WHERE id=$1",
    )
    .bind(id)
    .bind(observed.status)
    .bind(observed.summary)
    .bind(observed.evidence)
    .bind(observed.revision)
    .bind(start.elapsed().as_millis() as i64)
    .execute(&app.db)
    .await?;
    Ok(())
}

pub async fn recover(db: &PgPool) -> sqlx::Result<()> {
    // Startup holds the exclusive listener. No old worker can resume a queued test.
    finish(db, None).await
}

async fn finish(db: &PgPool, id: Option<Uuid>) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE testing.result SET status='blocked',summary='Execution interrupted.',
         duration_ms=0,updated_at=now() WHERE status IN ('running','queued') AND ($1::uuid IS NULL OR run_id=$1)")
        .bind(id).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE testing.run SET finished_at=clock_timestamp(), updated_at=now()
         WHERE finished_at IS NULL AND ($1::uuid IS NULL OR id=$1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub async fn list(app: &App) -> sqlx::Result<Vec<Value>> {
    sqlx::query_scalar("SELECT jsonb_build_object('id',r.id,'startedAt',r.started_at,'finishedAt',r.finished_at,
        'results', (SELECT jsonb_agg(jsonb_build_object(
             'key',test->>'key','name',test->>'name','host',host->>'name','resource',test->'resource'->>'name','status',status,'summary',summary)
             ORDER BY id) FROM testing.result WHERE run_id=r.id))
        FROM testing.run r WHERE target_key=$1 ORDER BY started_at DESC LIMIT 30")
        .bind(&app.catalog.base.key).fetch_all(&app.db).await
}

pub async fn detail(State(app): State<App>, Path(id): Path<Uuid>) -> Result<Json<Vec<Value>>> {
    let rows = sqlx::query_scalar(
        "SELECT jsonb_build_object('test',test,'host',host,'status',status,
        'summary',summary,'revision',revision,'evidence',evidence,'durationMs',duration_ms)
        FROM testing.result WHERE run_id=$1 AND EXISTS
        (SELECT 1 FROM testing.run WHERE id=$1 AND target_key=$2) ORDER BY id",
    )
    .bind(id)
    .bind(&app.catalog.base.key)
    .fetch_all(&app.db)
    .await?;
    if rows.is_empty() {
        return Err(Error(StatusCode::NOT_FOUND, "Run not found."));
    }
    Ok(Json(rows))
}
