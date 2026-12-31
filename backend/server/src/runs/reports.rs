//! Append a report snapshot without overwriting a previous attempt. The
//! executor checkpoint can reconstruct this step without running a test.

use super::{freeze::Frozen, worker::Job};
use crate::{App, Error, Project, Result};
use airstrike_executor::{ManualObservation, PARSER_REVISION, RunResult, VariantResult};
use airstrike_repo::Repo;
use airstrike_report::{Rendered, render};
use serde_json::Value;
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

// PostgreSQL rejects NUL even in a JSONB object key.
pub(super) fn contains_nul(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains('\0'),
        Value::Object(map) => map.iter().any(|(k, v)| k.contains('\0') || contains_nul(v)),
        Value::Array(items) => items.iter().any(contains_nul),
        _ => false,
    }
}

fn display_diagnostic(text: &mut String) {
    if text.contains('\0') {
        *text = format!("Escaped JSON {}", Value::String(std::mem::take(text)));
    }
}

/// Project only after comparing the original values. Encoding the whole
/// affected value preserves keys that differ by NUL versus a literal escape.
/// The checkpoint and native files keep the original observations.
fn project_native(row: &mut VariantResult) {
    // Reparse carries manual rows forward unchanged. Manual input already
    // rejects NUL, so its literal "$escaped_json" keys need no quoting.
    if row.native_id.is_empty() {
        return;
    }
    display_diagnostic(&mut row.reason);
    for attempt in &mut row.attempts {
        display_diagnostic(&mut attempt.reason);
        for check in &mut attempt.checks {
            display_diagnostic(&mut check.reason);
            for value in check.actual.iter_mut().chain(&mut check.expected) {
                // Quote literal uses of the marker too, so a test cannot
                // conflate a stored object with its encoded representation.
                if contains_nul(value) || value.get("$escaped_json").is_some() {
                    *value = serde_json::json!({"$escaped_json": value.to_string()});
                }
            }
        }
    }
}

fn manual(row: &VariantResult) -> impl Iterator<Item = &ManualObservation> {
    row.attempts
        .iter()
        .flat_map(|a| &a.checks)
        .filter_map(|c| c.manual.as_ref())
}

// A parser may split a receipt into different native attempts. Only the
// original assignment, receipts and signed observations can carry forward.
fn same_receipts(stored: &VariantResult, raw: &VariantResult) -> bool {
    fn receipts(row: &VariantResult) -> Vec<&[String]> {
        let mut files: Vec<_> = row.attempts.iter().map(|a| a.evidence.as_slice()).collect();
        files.dedup();
        files
    }
    !stored.native_id.is_empty()
        && stored.native_id == raw.native_id
        && stored.case_id == raw.case_id
        && stored.revision == raw.revision
        && stored.variant_id == raw.variant_id
        && stored.target == raw.target
        && stored.build == raw.build
        && stored.profile_id == raw.profile_id
        && !stored.attempts.is_empty()
        && stored
            .attempts
            .iter()
            .chain(&raw.attempts)
            .all(|a| !a.evidence.is_empty())
        && receipts(stored) == receipts(raw)
        && manual(stored).eq(manual(raw))
}

pub(super) type Assignment = (String, String, String);

pub(super) fn same_attempts(
    saved: &RunResult,
    checkpoint: &RunResult,
    targets: &[Assignment],
) -> bool {
    saved.results.len() == checkpoint.results.len()
        && saved
            .results
            .iter()
            .zip(&checkpoint.results)
            .all(|(stored, raw)| {
                let mut projected = raw.clone();
                project_native(&mut projected);
                projected == *stored
                    || (!targets.is_empty()
                        && !targets.iter().any(|(case, variant, target)| {
                            *case == raw.case_id
                                && *variant == raw.variant_id
                                && *target == raw.target
                        })
                        && same_receipts(stored, raw))
            })
}

// Only observe_batch can add a signed observation to an existing checkpoint.
// A retry may create new attempts, but never adds an observer.
pub(super) fn added_observations(saved: &RunResult, checkpoint: &RunResult) -> bool {
    saved.state == checkpoint.state
        && saved.elapsed_ms == checkpoint.elapsed_ms
        && saved.runner_ms == checkpoint.runner_ms
        && checkpoint.results.iter().flat_map(manual).count()
            > saved.results.iter().flat_map(manual).count()
}

fn native_attempts(result: &RunResult) -> impl Iterator<Item = &VariantResult> {
    result
        .results
        .iter()
        .filter(|r| !r.native_id.is_empty() && !r.attempts.is_empty())
}

pub(super) fn reparse_revision(result: &RunResult) -> Option<&'static str> {
    native_attempts(result).next().map(|_| PARSER_REVISION)
}

pub(super) fn needs_reparse(result: &RunResult, parser_revision: &str) -> bool {
    reparse_revision(result).is_some_and(|available| available != parser_revision)
}

pub(super) fn worker_path(path: &str) -> bool {
    let Some((invocation, file)) = path.split_once('/') else {
        return false;
    };
    if !invocation.strip_prefix("invocation-").is_some_and(|id| {
        id.parse::<u64>()
            .is_ok_and(|serial| serial > 0 && id == serial.to_string())
    }) {
        return false;
    }
    matches!(
        file,
        "stdout.log" | "stderr.log" | "process.json" | "events.jsonl" | "junit.xml"
    ) || airstrike_executor::is_screenshot(file)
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
    parser_revision: String,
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
    parser_revision: String,
    observed: Option<RunResult>,
) -> anyhow::Result<Snapshot> {
    let mut meta = frozen.meta.clone();
    for row in &mut result.results {
        project_native(row);
    }
    for diagnostic in result.issues.iter_mut().chain(&mut result.unknown) {
        display_diagnostic(diagnostic);
    }
    if let Some(saved) = observed {
        // The checkpoint owns the added observations and chronological log.
        // Keep the latest parser's diagnostics and untouched native rows,
        // which have already been projected for PostgreSQL.
        anyhow::ensure!(
            result.results.len() == saved.results.len(),
            "The checkpoint assignments changed."
        );
        for (row, stored) in result.results.iter_mut().zip(saved.results) {
            if *row == stored || manual(row).count() > manual(&stored).count() {
                continue;
            }
            anyhow::ensure!(
                same_receipts(&stored, row),
                "The checkpoint changed outside the observed assignments."
            );
            *row = stored;
        }
        result.issues = saved.issues;
        result.unknown = saved.unknown;
    }
    meta.output_depth = usize::from(generation > 1);
    meta.scope.push_str(&format!(
        " · Report v{generation} · Parser {parser_revision}"
    ));
    if needs_reparse(&result, &parser_revision) {
        let warning = "Reparse the saved native evidence before release review.";
        meta.omissions.push(warning.into());
        let native: BTreeSet<_> = native_attempts(&result)
            .map(|row| (&row.case_id, &row.variant_id))
            .collect();
        for (id, link) in &meta.required_links {
            if link
                .variant_ids
                .iter()
                .any(|v| native.contains(&(&link.case_id, v)))
            {
                meta.plan_gaps
                    .entry(id.clone())
                    .or_insert_with(|| warning.into());
            }
        }
    }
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
        parser_revision,
        paths,
        sizes,
        hashes,
        error,
    })
}

pub(super) async fn save(
    app: &App,
    project: &Project,
    job: Job,
    frozen: Arc<Frozen>,
    result: RunResult,
    parser_revision: String,
    observed: Option<RunResult>,
) -> Result<()> {
    let id = job.id;
    let generation = job.generation + 1;
    let known = digests(app, project.id, id).await?;
    let repo = project.repo.clone();
    let snapshot = tokio::task::spawn_blocking(move || {
        prepare(
            &repo,
            &frozen,
            result,
            known,
            generation,
            parser_revision,
            observed,
        )
    })
    .await??;
    let output = snapshot.output;
    let mut tx = app.db.begin().await?;
    let changed = sqlx::query(
        "UPDATE execution.run SET generation=$4, status=$5, error=$6, updated_at=now(),
                stop_requested_at=NULL
         WHERE account_id=$1 AND project_id=$2 AND id=$3 AND generation=$7
           AND status IN ('queued','running','paused','stopping')",
    )
    .bind(app.account_id)
    .bind(project.id)
    .bind(id)
    .bind(generation)
    .bind(&snapshot.result.state)
    .bind(&snapshot.error)
    .bind(job.generation)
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
    .bind(output.summary_md).bind(output.summary_html).bind(output.report_md).bind(output.report_html).bind(snapshot.parser_revision)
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
        assert!(worker_path("invocation-12/screenshot-1-2.png"));
        for name in [
            "report.md",
            ".executor/campaign.json",
            "invocation-3/../report.html",
            "invocation-+1/process.json",
            "invocation-007/stdout.log",
            "invocation-test/stderr.log",
            "invocation-4/private.txt",
            "invocation-0/screenshot-1-1.png",
            "invocation-1/screenshot-01-1.png",
            "invocation-1/screenshot-1-1.png/extra",
            "invocation-1/../screenshot-1-1.png",
            "invocation-1/other.png",
            "x/invocation-1/stdout.log",
        ] {
            assert!(!worker_path(name));
        }
        assert_eq!(file_path(1, "report.md"), "report.md");
        assert_eq!(file_path(2, "report.md"), "v2/report.md");
    }

    #[test]
    fn native_nul_preserves_the_observation_and_verdict() -> anyhow::Result<()> {
        use serde_json::json;
        let original = json!({"a\0b":["a\0b"],r"a\u0000b":"literal"});
        let checkpoint: RunResult = serde_json::from_value(json!({
            "run_id":"sample","test_revision":"tests","source_revision":"src","state":"completed",
            "results":[{"case_id":"read","revision":1,"variant_id":"guest","target":"local",
                "build":"revision","profile_id":"direct","native_id":"read","outcome":"failed",
                "reason":"reply\0","attempts":[{
                    "attempt":1,"native_attempt":1,"started":true,"outcome":"failed",
                    "native_outcome":"failed","reason":"bad\0response","cleanup":null,
                    "checks":[{"manual_by":"","step_id":"s","check_id":"v","required":true,
                        "cleanup":false,"expected":"x\0y","actual":original,"comparison":"eq",
                        "outcome":"failed","reason":"wrong\0value","manual":null}],
                    "evidence":[],"trials":0,"duration_ms":1
                }]}],"issues":["issue\0"],"unknown":["?\0"],"events":[],
            "discovered":1,"collected":1,"elapsed_ms":10,"runner_ms":0
        }))?;
        let mut saved = checkpoint.clone();
        project_native(&mut saved.results[0]);
        assert!(same_attempts(&saved, &checkpoint, &[]));
        let row = &saved.results[0];
        assert!(!contains_nul(&json!(row)));
        assert_eq!(row.outcome, airstrike_executor::Outcome::Failed);
        let check = &row.attempts[0].checks[0];
        let decode = |value: &Option<Value>| {
            serde_json::from_str::<Value>(
                value.as_ref().unwrap()["$escaped_json"].as_str().unwrap(),
            )
            .unwrap()
        };
        assert_eq!(decode(&check.expected), json!("x\0y"));
        assert_eq!(decode(&check.actual), original);
        let mut changed = checkpoint.clone();
        changed.results[0].attempts[0].checks[0].actual = check.actual.clone();
        assert!(!same_attempts(&saved, &changed, &[]));
        let manual = &mut changed.results[0];
        manual.native_id.clear();
        project_native(manual);
        assert_eq!(manual.attempts[0].checks[0].actual, check.actual);
        let check = &mut saved.results[0].attempts[0].checks[0];
        check.actual = Some(json!(r"x\u0000y"));
        assert!(!same_attempts(&saved, &checkpoint, &[]));
        Ok(())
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
             "cases":[],"bindings":[],"profiles":[],"targets":[],"limits":{},
             "selected":[{"case_id":"view","variant_id":"main"}]},
            "meta":{},"template":{"schema_version":1,"revision":1},"version":"1",
            "package_sha256":null,"routes":{},"include":[],"exclude":[],"inspect_tests":false
        }))?;
        let screenshot = "invocation-1/screenshot-1-1.png";
        let sample: RunResult = serde_json::from_value(json!({
            "run_id":"sample","test_revision":revision,"source_revision":"build","state":"completed",
            "results":[{"case_id":"view","revision":1,"variant_id":"main","target":"local",
                "build":"build","profile_id":"browser","native_id":"view","outcome":"failed",
                "reason":"wrong page","attempts":[{"attempt":1,"native_attempt":1,"started":true,
                    "outcome":"failed","reason":"wrong page","checks":[],"trials":0,
                    "evidence":[screenshot]}]}],
            "issues":["bad\0message"],"unknown":["id\0name"],"events":[{
                "time":"2026-06-30T10:00:00Z","source":"local","sequence":1,"attempt":1,"case_id":"",
                "variant_id":"","step_id":"","event":"chronology","evidence":"invocation-1/stdout.log"
            }],"discovered":0,"collected":0,"elapsed_ms":10,"runner_ms":0
        }))?;
        let raw = "invocation-1/stdout.log";
        repo.write_output("sample", raw, b"private output")?;
        let bytes = b"\x89PNG\r\n\x1a\n\x00";
        repo.write_output("sample", screenshot, bytes)?;
        let saved = prepare(
            &repo,
            &frozen,
            sample.clone(),
            Digests::new(),
            1,
            PARSER_REVISION.into(),
            None,
        )?;
        assert!(saved.error.is_empty());
        assert!(
            saved
                .output
                .report_html
                .contains(&format!("href=\"{screenshot}\""))
        );
        let db = serde_json::to_string(&(&saved.output, &saved.result))?;
        assert!(!db.contains("private output") && !db.contains("chronology"));
        assert!(!contains_nul(&json!((&saved.output, &saved.result))));
        assert!(saved.output.summary_html.contains(r"bad\u0000message"));
        assert!(saved.result.events.is_empty());
        assert!(String::from_utf8(repo.read_output("sample", "log.md")?)?.contains("chronology"));
        let known: Digests = saved.paths.into_iter().zip(saved.hashes).collect();
        assert_eq!(known[screenshot], digest(bytes));
        assert!(unavailable(Some(&repo), "sample", &sample, &known, 1).is_empty());
        let original = repo.read_output("sample", "report.html")?;
        std::fs::write(repo.output_dir("sample")?.join(raw), "changed")?;
        std::fs::remove_file(repo.output_dir("sample")?.join(screenshot))?;
        assert_eq!(
            unavailable(Some(&repo), "sample", &sample, &known, 1),
            [screenshot, raw]
        );
        prepare(
            &repo,
            &frozen,
            sample,
            known,
            2,
            PARSER_REVISION.into(),
            None,
        )?;
        assert_eq!(repo.read_output("sample", "report.html")?, original);
        assert!(repo.read_output("sample", "v2/report.md").is_ok());
        assert_eq!(repo.head()?, revision);
        Ok(())
    }
}
