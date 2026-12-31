//! User-facing summaries and role-limited projections of saved results.
//! Case links compare committed snapshots. Agent views exclude logs and raw observations.

use super::Selection;
use crate::{App, Error, Result, assets};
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
use std::collections::BTreeMap;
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
    journey_sources: DbJson<BTreeMap<String, String>>,
    #[serde(skip)]
    design_digests: Option<DbJson<BTreeMap<String, String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    case_titles: Option<DbJson<BTreeMap<String, String>>>,
    progress: Option<DbJson<Progress>>,
    pub error: String,
    pub(super) parser_revision: String,
    pub generation: i32,
    counts: Option<DbJson<Counts>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<DbJson<RunResult>>,
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_candidate: Option<bool>,
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reparse_revision: Option<&'static str>,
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
                CASE WHEN $3::uuid IS NOT NULL THEN r.frozen->'design_digests' END AS design_digests,
                COALESCE(p.parser_revision,'') AS parser_revision,
                CASE WHEN $3::uuid IS NOT NULL THEN (
                    SELECT jsonb_object_agg(c->>'id', c->>'title')
                    FROM jsonb_array_elements(r.frozen#>'{campaign,cases}') c
                    WHERE c->>'id' IN (
                        SELECT s->>'case_id' FROM jsonb_array_elements(r.selection->'selected') s
                    )
                ) END AS case_titles,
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
        if let Some(result) = &run.result {
            run.retry_candidate = Some(result.results.iter().any(|row| row.retry_candidate()));
            run.reparse_revision = super::reports::reparse_revision(result);
        }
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
#[serde(deny_unknown_fields)]
pub(super) struct Review {
    generation: i32,
}

/// Compare the original execution with decisions made since then. Reuse the
/// detail view's evidence hashes. Never claim work or issue another report.
pub(super) async fn review(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Query(request): Query<Review>,
) -> Result<Json<Value>> {
    let Json(run) = super::files::detail(State(app.clone()), Path((project, id))).await?;
    if run.status != "completed" || run.generation != request.generation {
        return Err(Error::conflict("Refresh and select a completed run."));
    }
    let result = run
        .result
        .ok_or_else(|| Error::conflict("No saved report."))?;
    // A manual-only report has no native receipts to reinterpret.
    if super::reports::needs_reparse(&result, &run.parser_revision) {
        return Err(Error::conflict(
            "Reparse the saved evidence before reviewing this run.",
        ));
    }
    let job = super::worker::Job {
        project,
        id,
        generation: request.generation,
    };
    let (product, frozen, selection) = job.inputs(&app).await?;
    let mut meta = frozen.review_meta(&app, &product, &selection).await?;
    meta.unavailable = run.unavailable;
    let current = airstrike_report::coverage(&meta, &frozen.campaign, &result)?;
    Ok(Json(json!({
        "generation":run.generation,
        "test_revision":result.test_revision,
        "source_revision":result.source_revision,
        "counts":current.counts,
        "obligations":current.obligations,
        "unavailable_count":meta.unavailable.len()
    })))
}

#[derive(Deserialize)]
pub(super) struct Filter {
    case_id: Option<String>,
    revision: Option<u32>,
    test_revision: Option<String>,
}

/// Use the same fingerprint as review. A case number alone cannot identify
/// its suite setup, boundary or pinned fixtures. Never trust a client digest.
async fn viewed_design(
    app: &App,
    project: Uuid,
    filter: &Filter,
) -> Result<(String, BTreeMap<String, String>)> {
    if filter
        .test_revision
        .as_ref()
        .is_some_and(|sha| sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::bad("Use the full Git revision from the case view."));
    }
    // The full tree derives procedure fingerprints from the source cases.
    let Some(case_id) = filter
        .case_id
        .clone()
        .filter(|id| !id.starts_with("journey."))
    else {
        let tree = assets::tree(app, project, filter.test_revision.as_deref()).await?;
        return Ok((tree.revision, tree.design_digests));
    };
    let repo = app.project(project).await?.repo;
    let revision = filter.test_revision.clone();
    tokio::task::spawn_blocking(move || {
        let revision = match revision {
            Some(sha) => sha,
            None => repo.head()?,
        };
        let mut digests = BTreeMap::new();
        if let Ok(digest) = assets::design_digest(&repo, &revision, &case_id) {
            digests.insert(case_id, digest);
        }
        Ok((revision, digests))
    })
    .await?
}

/// Prefer the latest exact design per variant and target. If none exists, keep
/// the newest historical evidence explicitly separate. Older snapshots with no
/// stored fingerprints can match only their original, valid Git revision.
pub(super) async fn case_results(
    State(app): State<App>,
    Path(project): Path<Uuid>,
    Query(filter): Query<Filter>,
) -> Result<Json<Vec<Value>>> {
    let (revision, digests) = viewed_design(&app, project, &filter).await?;
    // Extract each digest map once. Reading frozen (the entire campaign) for
    // each variant would repeatedly decompress all case records in that run.
    let values = sqlx::query_scalar(
        "WITH runs AS MATERIALIZED (
            SELECT id, created_at, generation, test_revision, frozen->'design_digests' AS digests
            FROM execution.run WHERE account_id=$1 AND project_id=$2 AND generation > 0
         )
         SELECT DISTINCT ON (v->>'case_id', v->>'revision', v->>'variant_id', v->>'target')
            jsonb_build_object(
                'case_id',v->>'case_id', 'revision',v->'revision', 'variant_id',v->>'variant_id',
                'target',v->>'target', 'outcome',v->>'outcome', 'test_revision',r.test_revision,
                'matches_design',proof.matches_design,
                'run_id',r.id, 'created_at',r.created_at, 'attempt',COALESCE(
                    (SELECT min((a->>'attempt')::bigint) FROM jsonb_array_elements(v->'attempts') a
                     WHERE a->>'outcome'='failed'), (v->'attempts'->-1->>'attempt')::bigint, 0))
         FROM runs r JOIN execution.report p ON (p.run_id,p.generation)=(r.id,r.generation)
         CROSS JOIN LATERAL jsonb_array_elements(p.result->'results') v
         CROSS JOIN LATERAL (
             SELECT COALESCE(
                 r.digests->>(v->>'case_id') = $5::jsonb->>(v->>'case_id'),
                 r.digests IS NULL AND r.test_revision=$6
                    AND $5::jsonb ? (v->>'case_id')
             ) AS matches_design
         ) proof
         WHERE ($3::text IS NULL OR v->>'case_id'=$3)
           AND ($4::bigint IS NULL OR (v->>'revision')::bigint=$4)
         ORDER BY v->>'case_id', v->>'revision', v->>'variant_id', v->>'target',
                  proof.matches_design DESC, r.created_at DESC, r.id DESC",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(filter.case_id)
    .bind(filter.revision.map(i64::from))
    .bind(DbJson(digests))
    .bind(revision)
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

/// Always show the assignment the user opened, even if it passed. Limit the
/// surrounding issues separately. An empty target is a real blocked assignment.
fn chat_rows(
    rows: &[VariantResult],
    selected: Option<(&str, &str, &str)>,
) -> (Option<Value>, Vec<Value>, usize) {
    let mut focused = None;
    let mut issues = Vec::new();
    let mut omitted = 0;
    for row in rows {
        if selected == Some((&row.case_id, &row.variant_id, &row.target)) {
            focused = Some(identities(row));
        } else if row.outcome != Outcome::Passed {
            if issues.len() < 20 {
                issues.push(identities(row));
            } else {
                omitted += 1;
            }
        }
    }
    (focused, issues, omitted)
}

pub(crate) async fn chat_context(
    app: &App,
    project: Uuid,
    id: Uuid,
    selected: Option<(&str, &str, &str)>,
) -> Result<Value> {
    let run = lookup(app, project, id).await?;
    let rows = run.result.as_ref().map_or(&[][..], |r| &r.results);
    let (focused, issues, omitted) = chat_rows(rows, selected);
    Ok(
        json!({"id":id, "generation":run.generation, "status":run.status, "trigger":run.trigger,
        "source_revision":run.source_revision, "test_revision":run.test_revision,
        "counts":run.counts, "error":run.error, "selected":focused,
        "issues":issues, "omitted_issues":omitted}),
    )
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
        "design_digests":run.design_digests,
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
    fn chat_pins_the_exact_assignment_even_when_passed_or_outside_the_issue_sample() {
        let row = |case: &str, variant: &str, target: &str, outcome: &str| {
            serde_json::from_value::<VariantResult>(json!({
                "case_id":case, "revision":1, "variant_id":variant, "target":target,
                "build":"one", "profile_id":"private", "native_id":"private",
                "outcome":outcome, "reason":"private", "attempts":[]
            }))
            .unwrap()
        };
        let mut rows = (0..21)
            .map(|i| row(&format!("case-{i}"), "one", "local", "failed"))
            .collect::<Vec<_>>();
        rows.extend([
            row("read", "guest", "local", "failed"),
            row("read", "member", "local", "passed"),
            row("read", "guest", "", "blocked"),
        ]);
        for (variant, target, expected, skipped) in [
            ("member", "local", "passed", 3),
            ("guest", "local", "failed", 2),
            ("guest", "", "blocked", 2),
        ] {
            let (selected, issues, omitted) = chat_rows(&rows, Some(("read", variant, target)));
            let selected = selected.unwrap();
            assert_eq!(selected["outcome"], expected);
            assert_eq!(selected["target"], target);
            assert_eq!(issues.len(), 20);
            assert_eq!(omitted, skipped);
            assert!(!json!([selected, issues]).to_string().contains("private"));
        }
        assert!(chat_rows(&rows, Some(("read", "member", ""))).0.is_none());
        let (selected, issues, _) = chat_rows(&rows, Some(("case-0", "one", "local")));
        assert_eq!(selected.unwrap()["case_id"], "case-0");
        assert_eq!(issues[0]["case_id"], "case-1");
        assert_eq!(chat_rows(&rows, None).2, 3);
    }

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
