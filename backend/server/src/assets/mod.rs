//! The test repository owns the versioned files. PostgreSQL owns the review
//! decisions. Every route resolves the repository through the active account.

mod bindings;
mod design;
mod edit;
mod snapshot;

pub(crate) use edit::{Actor, Edit, Saved, Stale, save};
pub(crate) use snapshot::Tree;

use crate::{App, Error, Result};
use airstrike_cases::{Mode, Procedure, Suite};
use airstrike_repo::Repo;
use anyhow::{Context, bail, ensure};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;
use uuid::Uuid;

const JOURNEY: &str = "journey.";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/projects/{id}/tree", get(show_tree))
        .route("/api/projects/{id}/assets", get(show_file).post(edit_file))
        .route("/api/projects/{id}/history", get(history))
        .route("/api/projects/{id}/resolve", get(resolve))
        .route("/api/projects/{id}/acceptance", post(accept))
}

#[derive(Deserialize)]
struct Snapshot {
    revision: Option<String>,
}

async fn show_tree(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<Snapshot>,
) -> Result<Json<Tree>> {
    Ok(Json(tree(&app, id, query.revision.as_deref()).await?))
}

/// The user view and the run freezer use the same definitions and decisions.
pub(crate) async fn tree(app: &App, id: Uuid, revision: Option<&str>) -> Result<Tree> {
    let repo = app.project(id).await?.repo;
    let revision = revision.map(str::to_owned);
    let decisions = sqlx::query_as::<_, (String, i64, Vec<u8>)>(
        "SELECT case_id, case_revision, design_digest FROM review.acceptance
         WHERE project_id = $1 AND account_id = $2",
    )
    .bind(id)
    .bind(app.account_id)
    .fetch_all(&app.db)
    .await?;
    Ok(
        spawn_blocking(move || Tree::load(&repo, revision, decisions.into_iter().collect()))
            .await??,
    )
}

/// Resolve paths and open Git on the blocking pool, away from the async
/// scheduler. No caller can pass a filesystem root or a different user.
async fn with_repo<T: Send + 'static>(
    app: &App,
    id: Uuid,
    op: impl FnOnce(&Repo) -> anyhow::Result<T> + Send + 'static,
) -> Result<T> {
    let repo = app.project(id).await?.repo;
    match spawn_blocking(move || op(&repo)).await? {
        Ok(value) => Ok(value),
        Err(e) if e.is::<Stale>() || e.is::<airstrike_repo::Conflict>() => {
            Err(Error::conflict(format!("{e:#}")))
        }
        Err(e) => Err(e.into()),
    }
}

fn at(repo: &Repo, revision: Option<String>) -> anyhow::Result<String> {
    match revision {
        Some(sha) if !sha.is_empty() => Ok(sha),
        _ => repo.head(),
    }
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
    revision: Option<String>,
    case_revision: Option<u32>,
}

async fn show_file(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<FileQuery>,
) -> Result<Json<Value>> {
    with_repo(&app, id, move |repo| {
        let mut sha = at(repo, query.revision)?;
        if let Some(number) = query.case_revision {
            sha = edit::pinned_case(repo, &sha, &query.path, number)?.0;
        }
        let bytes = repo.read(&sha, &query.path)?;
        let content = String::from_utf8(bytes).context("This file is not UTF-8 text.")?;
        Ok(json!({"path":query.path, "revision":sha, "content":content}))
    })
    .await
    .map(Json)
}

async fn edit_file(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(edit): Json<Edit>,
) -> Result<Json<Saved>> {
    let user = app.user.clone();
    with_repo(&app, id, move |repo| save(repo, &user, &edit, Actor::User))
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct HistoryQuery {
    #[serde(default)]
    path: String,
    revision: Option<String>,
}

#[derive(Serialize)]
struct Revision {
    revision: String,
    author: String,
    message: String,
    time: DateTime<Utc>,
}

async fn history(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<Revision>>> {
    with_repo(&app, id, move |repo| {
        let sha = at(repo, query.revision)?;
        repo.history_at(&sha, &query.path, usize::MAX)?
            .into_iter()
            .map(|item| {
                Ok(Revision {
                    revision: item.revision,
                    author: item.author,
                    message: item.message,
                    time: DateTime::from_timestamp(item.timestamp, 0)
                        .context("Invalid Git timestamp.")?,
                })
            })
            .collect()
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
struct Resolve {
    revision: Option<String>,
    case_id: Option<String>,
    variant: Option<String>,
    procedure_id: Option<String>,
}

async fn resolve(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Query(query): Query<Resolve>,
) -> Result<Json<Value>> {
    with_repo(&app, id, move |repo| query.read(repo))
        .await
        .map(Json)
}

impl Resolve {
    fn read(self, repo: &Repo) -> anyhow::Result<Value> {
        let sha = at(repo, self.revision)?;
        match (self.case_id, self.variant, self.procedure_id) {
            (Some(id), variant, None) => {
                let case = if id.starts_with(JOURNEY) {
                    let tree = Tree::load(repo, Some(sha.clone()), snapshot::Decisions::new())?;
                    tree.journeys
                        .into_iter()
                        .find(|case| case.id == id)
                        .context("No executable procedure matches the selected snapshot.")?
                } else {
                    edit::read_case(repo, &sha, &id)?
                };
                let case = design::with_rules(repo, &sha, &case)?;
                // A matrix uses the same ordered rows and literal rules as the writer.
                match variant {
                    Some(variant) => Ok(serde_json::to_value(case.resolve(&variant)?)?),
                    None => Ok(serde_json::to_value(case.resolve_all()?)?),
                }
            }
            (None, None, Some(id)) => {
                let bytes = repo.read(&sha, &format!("procedures/{id}.json"))?;
                let procedure: Procedure = serde_json::from_slice(&bytes)?;
                ensure!(procedure.id == id, "Procedure ID does not match its path.");
                Ok(serde_json::to_value(edit::review_procedure(
                    repo, &sha, &procedure,
                )?)?)
            }
            _ => bail!("Select a case with an optional variant, or select one procedure."),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acceptance {
    base: String,
    case_id: String,
    revision: u32,
    #[serde(default)]
    reason: String,
}

impl Acceptance {
    fn validate(&self, repo: &Repo) -> anyhow::Result<Vec<u8>> {
        edit::public_text(&self.reason)?;
        ensure!(
            !self.case_id.starts_with(JOURNEY),
            "A procedure cannot grant case acceptance."
        );
        let case = edit::read_case(repo, &self.base, &self.case_id)?;
        if case.revision != self.revision {
            bail!(Stale);
        }
        case.validate(Mode::Accept)?;
        let bytes = repo.read(&self.base, &format!("suites/{}.json", case.suite_id))?;
        let suite: Suite = serde_json::from_slice(&bytes)?;
        suite.validate()?;
        design::digest(repo, &self.base, &case, &suite)
    }
}

/// Only a direct user command can accept a design. An earlier draft can be
/// reviewed later without changing the review state frozen in a past report.
async fn accept(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(mut input): Json<Acceptance>,
) -> Result<Json<Value>> {
    if input.reason.trim().is_empty() {
        input.reason = "Accept this design revision for release review.".into();
    }
    let (input, digest) = with_repo(&app, id, move |repo| {
        let digest = input.validate(repo)?;
        Ok((input, digest))
    })
    .await?;
    let revision = i64::from(input.revision);
    let accepted_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "INSERT INTO review.acceptance
         (project_id, account_id, case_id, case_revision, test_revision, design_digest, reason)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (project_id, case_id, case_revision, design_digest) DO NOTHING
         RETURNING accepted_at",
    )
    .bind(id)
    .bind(app.account_id)
    .bind(&input.case_id)
    .bind(revision)
    .bind(&input.base)
    .bind(&digest)
    .bind(input.reason)
    .fetch_optional(&app.db)
    .await?;
    // A concurrent confirmation may have won. Observe it in a new statement
    // without changing the original decision, timestamp, actor or reason.
    let accepted_at = match accepted_at {
        Some(t) => t,
        None => {
            sqlx::query_scalar(
                "SELECT accepted_at FROM review.acceptance
             WHERE project_id=$1 AND account_id=$2 AND case_id=$3
               AND case_revision=$4 AND design_digest=$5",
            )
            .bind(id)
            .bind(app.account_id)
            .bind(&input.case_id)
            .bind(revision)
            .bind(digest)
            .fetch_one(&app.db)
            .await?
        }
    };
    Ok(Json(json!({
        "case_id":input.case_id, "revision":revision, "accepted_at":accepted_at
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;

    #[test]
    fn matrix_rows_match_single_variants_and_writer() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("app");
        std::fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &temp.path().join("product-tests"))?;
        let description = json!({
            "schema_version":1,"id":"rename","revision":1,"title":"Rename","suite_id":"docs",
            "rules":{"refused":"1"},
            "variants":[
                {"id":"viewer","inputs":{"name":"Draft"},"expected":{"status":{"$rule":"refused"}}},
                {"id":"editor","inputs":{"name":"Final"},"expected":{"status":200}}
            ],
            "steps":[{"id":"save","checks":[
                {"id":"status"},{"id":"saved","expected":{"$input":"name"}},
                {"id":"error","expected":null},{"id":"pending"}
            ]}]
        });
        let rule = |status: u32| {
            Change::write(
                "fixtures/rules/refused.json",
                json!({"id":"refused","version":"1","expected":status}).to_string(),
            )
        };
        let revision = repo.commit(
            &repo.init()?,
            "Designer",
            "Describe rename",
            &[
                Change::write("cases/rename.json", description.to_string()),
                rule(403),
            ],
        )?;
        repo.commit(
            &revision,
            "Designer",
            "Change the current rule",
            &[rule(401)],
        )?;

        let query = |variant: Option<&str>| {
            Resolve {
                revision: Some(revision.clone()),
                case_id: Some("rename".into()),
                procedure_id: None,
                variant: variant.map(str::to_owned),
            }
            .read(&repo)
        };
        let matrix = query(None)?;
        let source = edit::read_case(&repo, &revision, "rename")?;
        let writer = design::with_rules(&repo, &revision, &source)?.resolve_all()?;
        assert_eq!(matrix, serde_json::to_value(writer)?);
        assert_eq!(matrix[0], query(Some("viewer"))?);
        assert_eq!(matrix[1], query(Some("editor"))?);
        assert_eq!(matrix[0]["steps"][0]["checks"][0]["expected"], 403);
        assert_eq!(matrix[1]["steps"][0]["checks"][1]["expected"], "Final");
        assert_eq!(
            matrix[0]["steps"][0]["checks"][2].get("expected"),
            Some(&Value::Null)
        );
        assert!(matrix[0]["steps"][0]["checks"][3].get("expected").is_none());
        assert!(query(Some("missing")).is_err());
        Ok(())
    }
}
