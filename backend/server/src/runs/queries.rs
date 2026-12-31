//! User-facing summaries and role-limited projections of saved results.
//! No query to this module reads a log or a live checkout.

use super::Selection;
use crate::{App, Error, Result};
use airstrike_executor::{Outcome, Progress, RunResult, VariantResult};
use airstrike_report::Counts;
use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::types::Json as DbJson;
use uuid::Uuid;

pub(super) const FILES: [&str; 5] = [
    "summary.md",
    "summary.html",
    "report.md",
    "report.html",
    "log.md",
];

#[derive(Serialize, Deserialize)]
struct Build {
    id: String,
    build: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Run {
    pub id: Uuid,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub status: String,
    trigger: String,
    source_revision: String,
    test_revision: String,
    selection: DbJson<Selection>,
    targets: DbJson<Vec<Build>>,
    journey_sources: DbJson<std::collections::BTreeMap<String, String>>,
    progress: Option<DbJson<Progress>>,
    pub error: String,
    parser_revision: String,
    pub generation: i32,
    counts: Option<DbJson<Counts>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<DbJson<RunResult>>,
    #[sqlx(skip)]
    files: Vec<&'static str>,
    #[sqlx(skip)]
    pub unavailable: Vec<String>,
}

async fn load(app: &App, project: Uuid, id: Option<Uuid>) -> Result<Vec<Run>> {
    // Do not read every attempt in the project when displaying recent starts.
    let mut runs = sqlx::query_as::<_, Run>(
        "SELECT r.id, r.created_at, r.updated_at, r.status, r.trigger_name AS trigger,
                r.source_revision, r.test_revision, r.selection, r.progress, r.error,
                r.frozen->'campaign'->'targets' AS targets, r.generation, p.counts,
                COALESCE(r.frozen->'meta'->'journey_sources','{}'::jsonb) AS journey_sources,
                COALESCE(p.parser_revision,'') AS parser_revision,
                CASE WHEN $3::uuid IS NOT NULL THEN p.result END AS result
         FROM execution.run r LEFT JOIN execution.report p ON p.run_id=r.id AND p.generation=r.generation
         WHERE r.account_id=$1 AND r.project_id=$2 AND ($3 IS NULL OR r.id=$3)
         ORDER BY r.created_at DESC, r.id DESC",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .fetch_all(&app.db)
    .await?;
    for run in &mut runs {
        if run.generation > 0 {
            run.files.extend(FILES);
        }
    }
    Ok(runs)
}

pub(super) async fn lookup(app: &App, project: Uuid, id: Uuid) -> Result<Run> {
    load(app, project, Some(id))
        .await?
        .pop()
        .ok_or_else(|| Error::not_found("Run not found."))
}

pub(super) async fn list(
    State(app): State<App>,
    Path(project): Path<Uuid>,
) -> Result<Json<Vec<Run>>> {
    Ok(Json(load(&app, project, None).await?))
}

#[derive(Deserialize)]
pub(super) struct Filter {
    case_id: Option<String>,
    revision: Option<u32>,
}

/// Link each reviewed variant to the latest evidence for the same design and
/// target. If an attempt failed before a successful retry, link the failure.
pub(super) async fn case_results(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Query(filter): Query<Filter>,
) -> Result<Json<Vec<Value>>> {
    let values = sqlx::query_scalar(
        "SELECT DISTINCT ON (v->>'case_id', v->>'revision', v->>'variant_id', v->>'target')
            jsonb_build_object(
                'case_id',v->>'case_id', 'revision',v->'revision', 'variant_id',v->>'variant_id',
                'target',v->>'target', 'outcome',v->>'outcome', 'test_revision',r.test_revision,
                'run_id',r.id, 'created_at',r.created_at, 'attempt',COALESCE(
                    (SELECT min((a->>'attempt')::bigint) FROM jsonb_array_elements(v->'attempts') a
                     WHERE a->>'outcome'='failed'), (v->'attempts'->-1->>'attempt')::bigint, 0))
         FROM execution.run r JOIN execution.report p ON (p.run_id,p.generation)=(r.id,r.generation)
         CROSS JOIN LATERAL jsonb_array_elements(p.result->'results') v
         WHERE r.account_id=$1 AND r.project_id=$2
           AND ($3::text IS NULL OR v->>'case_id'=$3)
           AND ($4::bigint IS NULL OR (v->>'revision')::bigint=$4)
         ORDER BY v->>'case_id', v->>'revision', v->>'variant_id', v->>'target', r.created_at DESC, r.id DESC",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(filter.case_id)
    .bind(filter.revision.map(i64::from))
    .fetch_all(&app.db)
    .await?;
    Ok(Json(values))
}

// Build the permitted view from an allowlist. Adding an executor field must
// never forward test output, passwords or manual observations to a model.
fn identities(row: &VariantResult) -> Value {
    let attempts: Vec<_> = row
        .attempts
        .iter()
        .map(|a| {
            let checks: Vec<_> = a
                .checks
                .iter()
                .map(|c| json!({"check_id":c.check_id, "outcome":c.outcome}))
                .collect();
            json!({"attempt":a.attempt, "native_attempt":a.native_attempt,
            "outcome":a.outcome, "cleanup":a.cleanup, "checks":checks})
        })
        .collect();
    json!({"case_id":row.case_id, "revision":row.revision, "variant_id":row.variant_id,
        "target":row.target, "build":row.build, "outcome":row.outcome, "attempts":attempts})
}

pub(crate) async fn chat_context(app: &App, project: Uuid, id: Uuid) -> Result<Value> {
    let run = lookup(app, project, id).await?;
    let issues: Vec<_> = run
        .result
        .as_ref()
        .into_iter()
        .flat_map(|r| &r.results)
        .filter(|row| row.outcome != Outcome::Passed)
        .take(20)
        .map(identities)
        .collect();
    Ok(json!({"id":id, "status":run.status, "trigger":run.trigger,
        "source_revision":run.source_revision, "test_revision":run.test_revision,
        "counts":run.counts, "error":run.error, "issues":issues}))
}

fn maintenance_view(run: &Run) -> Value {
    let rows: Vec<_> = run
        .result
        .as_ref()
        .into_iter()
        .flat_map(|r| &r.results)
        .map(identities)
        .collect();
    json!({"id":run.id, "generation":run.generation,
        "source_revision":run.source_revision, "test_revision":run.test_revision,
        "selection":{"purpose":run.selection.purpose}, "result":{"results":rows}})
}

/// The comparison must use the same code, test revision and packaged build.
/// The maintenance stage also verifies each matching target's build.
pub(crate) async fn maintenance_context(app: &App, project: Uuid, id: Uuid) -> Result<Value> {
    let current = lookup(app, project, id).await?;
    let comparison = sqlx::query_scalar::<_, Uuid>(
        "SELECT other.id FROM execution.run current_run JOIN execution.run other
           ON other.project_id=current_run.project_id AND other.account_id=current_run.account_id
          AND other.source_revision=current_run.source_revision AND other.test_revision=current_run.test_revision
          AND (other.frozen->>'package_sha256') IS NOT DISTINCT FROM (current_run.frozen->>'package_sha256')
         WHERE current_run.account_id=$1 AND current_run.project_id=$2 AND current_run.id=$3
          AND other.generation > 0 AND other.status='completed'
          AND (other.selection->>'purpose' IN ('pr','merge')) <> (current_run.selection->>'purpose' IN ('pr','merge'))
         ORDER BY other.created_at DESC, other.id DESC LIMIT 1",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let other = match comparison {
        Some(id) => Some(maintenance_view(&lookup(app, project, id).await?)),
        None => None,
    };
    Ok(json!({"current":maintenance_view(&current), "comparison":other}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_context_keeps_retries_without_raw_or_observed_data() {
        let row: VariantResult = serde_json::from_value(json!({
            "case_id":"rename","revision":3,"variant_id":"guest","target":"local",
            "build":"revision","profile_id":"private","native_id":"private",
            "outcome":"failed","reason":"private","attempts":[
                {"attempt":1,"native_attempt":1,"started":true,"outcome":"failed","reason":"private",
                 "checks":[{"check_id":"reply","step_id":"one","manual_by":"private","required":true,
                  "cleanup":false,"comparison":"eq","expected":"private","actual":"private",
                  "outcome":"failed","reason":"private"}],"evidence":["private"],"trials":0},
                {"attempt":2,"native_attempt":1,"started":true,"outcome":"passed","reason":"private",
                 "checks":[],"evidence":[],"trials":0}
            ]
        })).unwrap();
        let view = identities(&row);
        assert_eq!(view["attempts"][0]["checks"][0]["check_id"], "reply");
        assert_eq!(view["attempts"][1]["outcome"], "passed");
        assert!(!view.to_string().contains("private"));
    }
}
