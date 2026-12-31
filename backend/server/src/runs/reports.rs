//! Append a report snapshot without overwriting a previous attempt. The
//! executor checkpoint can reconstruct this step without running a test.

use super::freeze::Frozen;
use crate::{App, Error, Project, Result};
use airstrike_executor::{PARSER_REVISION, RunResult};
use airstrike_repo::Repo;
use airstrike_report::{Rendered, render};
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use uuid::Uuid;

/// Generation one keeps the usual file names at the run root. All later
/// corrections and retries get their own directory, with working local links.
pub(super) fn file_path(generation: i32, name: &str) -> String {
    if generation == 1 {
        name.to_owned()
    } else {
        format!("v{generation}/{name}")
    }
}

pub(super) fn digest(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

pub(super) fn worker_path(path: &str) -> bool {
    let Some((invocation, file)) = path.split_once('/') else {
        return false;
    };
    invocation.strip_prefix("invocation-").is_some_and(|id| {
        id.parse::<u64>()
            .is_ok_and(|serial| id == serial.to_string())
    }) && matches!(
        file,
        "stdout.log" | "stderr.log" | "process.json" | "events.jsonl" | "junit.xml"
    )
}

fn references(result: &RunResult) -> BTreeSet<&str> {
    result
        .results
        .iter()
        .flat_map(|r| &r.attempts)
        .flat_map(|a| &a.evidence)
        .chain(result.events.iter().map(|e| &e.evidence))
        .filter(|path| !path.is_empty())
        .map(String::as_str)
        .collect()
}

type Digests = BTreeMap<String, Vec<u8>>;

pub(super) async fn digests(app: &App, project: Uuid, id: Uuid) -> Result<Digests> {
    let entries: Vec<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT e.path, e.sha256 FROM execution.evidence e JOIN execution.run r ON r.id=e.run_id
         WHERE r.account_id=$1 AND r.project_id=$2 AND r.id=$3",
    )
    .bind(app.account_id)
    .bind(project)
    .bind(id)
    .fetch_all(&app.db)
    .await?;
    Ok(entries.into_iter().collect())
}

pub(super) fn unavailable(
    repo: Option<&Repo>,
    id: &str,
    result: &RunResult,
    known: &Digests,
    generation: i32,
) -> Vec<String> {
    let log = file_path(generation, "log.md");
    let mut paths = references(result);
    paths.extend(known.keys().filter(|p| worker_path(p)).map(String::as_str));
    paths.insert(&log);
    paths
        .into_iter()
        .filter(|path| {
            !known.get(*path).is_some_and(|expected| {
                repo.and_then(|r| r.read_output(id, path).ok())
                    .is_some_and(|bytes| digest(&bytes) == *expected)
            })
        })
        .map(str::to_owned)
        .collect()
}

struct Snapshot {
    result: RunResult,
    output: Rendered,
    paths: Vec<String>,
    sizes: Vec<i64>,
    hashes: Vec<Vec<u8>>,
    error: String,
}

fn prepare(
    repo: &Repo,
    frozen: &Frozen,
    mut result: RunResult,
    known: Digests,
    generation: i32,
) -> anyhow::Result<Snapshot> {
    let mut meta = frozen.meta.clone();
    meta.output_depth = usize::from(generation > 1);
    meta.scope.push_str(&format!(
        " · Report v{generation} · Parser {PARSER_REVISION}"
    ));
    let id = &result.run_id;
    let mut paths = vec![];
    let mut sizes = vec![];
    let mut hashes = vec![];
    for path in references(&result) {
        if worker_path(path)
            && let Ok(bytes) = repo.read_output(id, path)
        {
            let hash = digest(&bytes);
            if let Some(original) = known.get(path) {
                if *original == hash {
                    continue;
                }
            } else {
                paths.push(path.to_owned());
                sizes.push(bytes.len() as i64);
                hashes.push(hash);
                continue;
            }
        }
        meta.unavailable.push(path.to_owned());
    }
    let output = render(&meta, &frozen.campaign, &result, &frozen.template)?;
    let mut unsaved = vec![];
    for (name, text) in output.files() {
        let path = file_path(generation, name);
        if repo.write_output(id, &path, text.as_bytes()).is_err() {
            unsaved.push(name);
        }
        if name == "log.md" {
            paths.push(path);
            sizes.push(text.len() as i64);
            hashes.push(digest(text.as_bytes()));
        }
    }
    let error = if unsaved.is_empty() {
        String::new()
    } else {
        format!(
            "Could not save {} in the test workspace. The summary and report are in PostgreSQL.",
            unsaved.join(", ")
        )
    };
    // The chronological event stream and raw output never enter PostgreSQL.
    result.events.clear();
    Ok(Snapshot {
        result,
        output,
        paths,
        sizes,
        hashes,
        error,
    })
}

pub(super) async fn save(
    app: &App,
    project: &Project,
    id: Uuid,
    frozen: Arc<Frozen>,
    result: RunResult,
    previous: i32,
) -> Result<()> {
    let generation = previous + 1;
    let known = digests(app, project.id, id).await?;
    let repo = project.repo.clone();
    let snapshot =
        tokio::task::spawn_blocking(move || prepare(&repo, &frozen, result, known, generation))
            .await??;
    let output = snapshot.output;
    let mut tx = app.db.begin().await?;
    let changed = sqlx::query(
        "UPDATE execution.run SET generation=$4, status=$5, error=$6, updated_at=now()
         WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$7
           AND status IN ('queued','running','paused','stopping')",
    )
    .bind(app.account_id)
    .bind(project.id)
    .bind(id)
    .bind(generation)
    .bind(&snapshot.result.state)
    .bind(&snapshot.error)
    .bind(previous)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(Error::conflict(
            "The run changed before the report could be saved.",
        ));
    }
    sqlx::query(
        "INSERT INTO execution.report (run_id,generation,counts,result,summary_md,summary_html,report_md,report_html,parser_revision)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id).bind(generation).bind(Json(output.counts)).bind(Json(snapshot.result))
    .bind(output.summary_md).bind(output.summary_html).bind(output.report_md).bind(output.report_html).bind(PARSER_REVISION)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO execution.evidence (run_id,path,byte_count,sha256)
         SELECT $1, path, size, hash FROM unnest($2::text[], $3::bigint[], $4::bytea[]) AS files(path,size,hash)",
    )
    .bind(id).bind(snapshot.paths).bind(snapshot.sizes).bind(snapshot.hashes).execute(&mut *tx).await?;
    tx.commit().await?;

    // A maintenance proposal is separate, optional work. Its failure cannot
    // change the run, trigger another attempt or discard the report.
    if crate::workflows::on_report(app, project.id, id)
        .await
        .is_err()
    {
        tracing::warn!(run=%id, "Could not submit this report for maintenance review");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_paths_are_exact_worker_outputs() {
        assert!(worker_path("invocation-12/stdout.log"));
        for name in [
            "report.md",
            ".executor/campaign.json",
            "invocation-3/../report.html",
            "invocation-+1/process.json",
            "invocation-007/stdout.log",
            "invocation-test/stderr.log",
            "invocation-4/private.txt",
            "x/invocation-1/stdout.log",
        ] {
            assert!(!worker_path(name));
        }
        assert_eq!(file_path(1, "report.md"), "report.md");
        assert_eq!(file_path(2, "report.md"), "v2/report.md");
    }

    #[test]
    fn local_logs_and_raw_evidence_are_distinct_from_database_content() -> anyhow::Result<()> {
        use serde_json::json;
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("app");
        std::fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &dir.path().join("tests"))?;
        let revision = repo.init()?;
        let frozen: Frozen = serde_json::from_value(json!({
            "campaign":{"run_id":"sample","test_revision":revision,"source_revision":"build",
             "cases":[],"bindings":[],"profiles":[],"selected":[],"targets":[],"limits":{}},
            "meta":{},"template":{"schema_version":1,"revision":1},"version":"1",
            "package_sha256":null,"routes":{},"include":[],"exclude":[],"inspect_tests":false
        }))?;
        let sample: RunResult = serde_json::from_value(json!({
            "run_id":"sample","test_revision":revision,"source_revision":"build","state":"completed",
            "results":[],"issues":[],"unknown":[],"events":[{
                "time":"2026-06-30T10:00:00Z","source":"local","sequence":1,"attempt":1,"case_id":"",
                "variant_id":"","step_id":"","event":"chronology","evidence":"invocation-1/stdout.log"
            }],"discovered":0,"collected":0,"elapsed_ms":10,"runner_ms":0
        }))?;
        let raw = "invocation-1/stdout.log";
        repo.write_output("sample", raw, b"private output")?;
        let saved = prepare(&repo, &frozen, sample.clone(), Digests::new(), 1)?;
        assert!(saved.error.is_empty());
        let db = serde_json::to_string(&(&saved.output, &saved.result))?;
        assert!(!db.contains("private output") && !db.contains("chronology"));
        assert!(saved.result.events.is_empty());
        assert!(String::from_utf8(repo.read_output("sample", "log.md")?)?.contains("chronology"));
        let known: Digests = saved.paths.into_iter().zip(saved.hashes).collect();
        assert!(unavailable(Some(&repo), "sample", &sample, &known, 1).is_empty());
        let original = repo.read_output("sample", "report.html")?;
        std::fs::write(repo.output_dir("sample")?.join(raw), "changed")?;
        assert_eq!(
            unavailable(Some(&repo), "sample", &sample, &known, 1),
            [raw]
        );
        prepare(&repo, &frozen, sample, known, 2)?;
        assert_eq!(repo.read_output("sample", "report.html")?, original);
        assert!(repo.read_output("sample", "v2/report.md").is_ok());
        assert_eq!(repo.head()?, revision);
        Ok(())
    }
}
