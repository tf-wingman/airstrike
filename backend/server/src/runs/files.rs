//! Serve only registered evidence and deterministic report snapshots. Never
//! expose the executor checkpoint, arbitrary files, or active runner content.

use super::{
    freeze::Frozen,
    queries::{self, FILES, Run},
    reports,
};
use crate::{App, Error, Result};
use airstrike_executor::{Workspace, read_checkpoint};
use airstrike_report::render_log;
use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use sqlx::types::Json as DbJson;
use uuid::Uuid;

pub(super) async fn detail(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Run>> {
    let mut run = queries::lookup(&app, project, id).await?;
    if run.result.is_some() {
        let known = reports::digests(&app, project, id).await?;
        let repo = app.project(project).await.ok().map(|p| p.repo);
        run = tokio::task::spawn_blocking(move || {
            if let Some(result) = &run.result {
                run.unavailable = reports::unavailable(
                    repo.as_ref(),
                    &id.to_string(),
                    result,
                    &known,
                    run.generation,
                );
            }
            run
        })
        .await?;
    }
    Ok(Json(run))
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    path: String,
}

/// The query endpoint follows the latest report. The path endpoint always
/// denotes one immutable version so that sibling links work in a browser.
pub(super) async fn latest(
    State(app): State<App>,
    Path((project, id)): Path<(Uuid, Uuid)>,
    Query(query): Query<FileQuery>,
) -> Result<Response> {
    let mut path = query.path;
    if FILES.contains(&path.as_str()) {
        let generation: i32 = sqlx::query_scalar(
            "SELECT generation FROM execution.run WHERE account_id=$1 AND project_id=$2
             AND id=$3 AND generation>0",
        )
        .bind(app.account_id)
        .bind(project)
        .bind(id)
        .fetch_one(&app.db)
        .await?;
        path = reports::file_path(generation, &path);
        if path.ends_with(".html") {
            return Ok(Redirect::temporary(&format!(
                "/api/projects/{project}/runs/{id}/files/{path}"
            ))
            .into_response());
        }
    }
    exact(State(app), Path((project, id, path))).await
}

fn report_path(path: &str) -> Option<(i32, &str)> {
    let (generation, name) = if let Some((folder, name)) = path.split_once('/') {
        (folder.strip_prefix('v')?.parse::<i32>().ok()?, name)
    } else {
        (1, path)
    };
    (generation > 0 && FILES.contains(&name) && path == reports::file_path(generation, name))
        .then_some((generation, name))
}

fn serve(bytes: Vec<u8>, content_type: &str, filename: &str) -> Result<Response> {
    let disposition = if filename.ends_with(".html") {
        "inline"
    } else {
        "attachment"
    };
    let policy = "sandbox allow-downloads; default-src 'none'; style-src 'unsafe-inline'; \
                  frame-ancestors 'none'; base-uri 'none'";
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(
            header::CONTENT_DISPOSITION,
            format!("{disposition}; filename=\"{filename}\""),
        )
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .body(Body::from(bytes))
        .map_err(|_| Error::internal("Cannot send the requested file."))
}

/// Use the saved report, never an HTML file someone edited in a checkout.
/// Recreate a missing workspace copy without re-running any product action.
async fn report(
    app: &App,
    project: Uuid,
    id: Uuid,
    generation: i32,
    name: &str,
    path: String,
) -> Result<Response> {
    let contents: String = sqlx::query_scalar(
        "SELECT CASE $5::text WHEN 'summary.md' THEN p.summary_md WHEN 'summary.html' THEN p.summary_html
                 WHEN 'report.md' THEN p.report_md WHEN 'report.html' THEN p.report_html END
         FROM execution.report p JOIN execution.run r ON r.id=p.run_id
         WHERE r.account_id=$1 AND r.project_id=$2 AND r.id=$3 AND p.generation=$4",
    ).bind(app.account_id).bind(project).bind(id).bind(generation).bind(name)
      .fetch_one(&app.db).await?;
    let mut bytes = contents.into_bytes();
    if let Ok(project) = app.project(project).await {
        bytes = tokio::task::spawn_blocking(move || {
            if project
                .repo
                .write_output(&id.to_string(), &path, &bytes)
                .is_err()
            {
                tracing::warn!(run=%id,"Could not restore the local report copy");
            }
            bytes
        })
        .await?;
    }
    if name.ends_with(".html") {
        serve(bytes, "text/html; charset=utf-8", name)
    } else {
        serve(bytes, "text/markdown; charset=utf-8", name)
    }
}

/// The checkpoint can recreate a lost log only if the same event stream still
/// exists. An earlier log can never be replaced by a later attempt's log.
async fn restore_log(
    app: &App,
    project: Uuid,
    id: Uuid,
    generation: i32,
    expected: Vec<u8>,
) -> Result<Vec<u8>> {
    let DbJson(frozen): DbJson<Frozen> = sqlx::query_scalar(
        "SELECT frozen FROM execution.run WHERE account_id=$1 AND project_id=$2
             AND id=$3 AND generation=$4",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .bind(generation)
    .fetch_one(&app.db)
    .await?;
    let repo = app.project(project).await?.repo;
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let id = id.to_string();
        let workspace = Workspace::new(Default::default(), None, repo.output_dir(&id)?);
        let result = read_checkpoint(&frozen.campaign, &workspace)?;
        let mut meta = frozen.meta;
        meta.output_depth = usize::from(generation > 1);
        let bytes = render_log(&meta, &result, &frozen.template)?.into_bytes();
        if reports::digest(&bytes) != expected {
            return Err(Error::not_found("Original event log unavailable."));
        }
        repo.write_output(&id, &reports::file_path(generation, "log.md"), &bytes)?;
        Ok(bytes)
    })
    .await?
}

pub(super) async fn exact(
    State(app): State<App>,
    Path((project, id, path)): Path<(Uuid, Uuid, String)>,
) -> Result<Response> {
    let log = match report_path(&path) {
        Some((generation, "log.md")) => Some(generation),
        Some((generation, name)) => {
            return report(&app, project, id, generation, name, path.clone()).await;
        }
        None if reports::worker_path(&path) => None,
        None => return Err(Error::not_found("Unknown run file.")),
    };
    let expected: Vec<u8> = sqlx::query_scalar(
        "SELECT e.sha256 FROM execution.evidence e JOIN execution.run r ON r.id=e.run_id
         WHERE r.account_id=$1 AND r.project_id=$2 AND r.id=$3 AND e.path=$4",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .bind(&path)
    .fetch_one(&app.db)
    .await?;
    let repo = app.project(project).await?.repo;
    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
    let bytes =
        tokio::task::spawn_blocking(move || repo.read_output(&id.to_string(), &path)).await?;
    let bytes = match bytes {
        Ok(data) if reports::digest(&data) == expected => data,
        Ok(_) => {
            return Err(Error::conflict(
                "The evidence file changed after this report was saved.",
            ));
        }
        Err(_) if let Some(generation) = log => {
            restore_log(&app, project, id, generation, expected).await?
        }
        Err(_) => return Err(Error::not_found("Evidence file unavailable.")),
    };
    if log.is_some() {
        serve(bytes, "text/markdown; charset=utf-8", &name)
    } else {
        serve(bytes, "application/octet-stream", &name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_paths_have_no_aliases_or_traversal() {
        assert_eq!(report_path("summary.md"), Some((1, "summary.md")));
        assert_eq!(report_path("v2/report.html"), Some((2, "report.html")));
        for path in [
            "v0/log.md",
            "v1/log.md",
            "v03/log.md",
            "../summary.md",
            "v2/../log.md",
            "/report.md",
            "v2/.executor/checkpoint.json",
            "v3/file.html",
        ] {
            assert_eq!(report_path(path), None);
        }
    }

    #[test]
    fn downloads_do_not_run_scripts_in_the_application_origin() {
        let response = serve(
            b"<script>alert()</script>".to_vec(),
            "application/octet-stream",
            "stdout.log",
        )
        .unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename=\"stdout.log\""
        );
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.contains("sandbox") && !policy.contains("allow-scripts"));
    }
}
