use super::{
    EXISTING_PATH, Existing, ExistingSuite,
    evidence::{Batch, Extract, batches},
    proposal::object,
    understand::{discover, sources},
};
use airstrike_discovery::Inventory;
use airstrike_harness::{Output, Stage};
use airstrike_methods::{IMPLEMENTATIONS, question};
use anyhow::{Result, ensure};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    path: String,
    line: usize,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Note {
    path: String,
    runner: String,
    implementation: String,
    owner: String,
    executor: String,
    fixtures: Vec<String>,
    checks: Vec<String>,
    limits: Vec<String>,
    evidence: Vec<Location>,
}

impl Note {
    fn supported_by(&mut self, excerpts: &[Extract]) -> bool {
        self.evidence.retain(|e| {
            excerpts
                .iter()
                .any(|s| s.path == e.path && s.lines.contains_key(&e.line))
        });
        self.evidence.iter().any(|e| e.path == self.path)
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Review {
    suites: Vec<Note>,
    gaps: Vec<String>,
}

fn schema(assigned: &BTreeSet<(String, String)>) -> Value {
    let text = json!({"type":"string"});
    let list = json!({"type":"array","items":text});
    let choices = IMPLEMENTATIONS
        .iter()
        .map(|m| m.id.as_str())
        .chain(["unknown"])
        .collect::<Vec<_>>();
    let paths: BTreeSet<_> = assigned.iter().map(|(p, _)| p).collect();
    let runners: BTreeSet<_> = assigned.iter().map(|(_, r)| r).collect();
    let location = object(json!({"path":text,"line":{"type":"integer"}}));
    let note = object(json!({
        "path":{"type":"string","enum":paths},"runner":{"type":"string","enum":runners},
        "owner":text,"executor":text,
        "implementation":{"type":"string","enum":choices},
        "fixtures":list,"checks":list,"limits":list,"evidence":{"type":"array","items":location}
    }));
    object(json!({"suites":{"type":"array","items":note},"gaps":list}))
}

async fn review(
    ctx: &Stage,
    index: Arc<Inventory>,
    ordinal: usize,
    batch: Batch,
) -> Result<Review> {
    ensure!(!ctx.stopped(), "Inspection stopped");
    let excerpts = sources(ctx, index.clone(), batch.clone()).await?;
    let mut assigned = BTreeSet::new();
    let mut tests = Vec::new();
    for &i in &batch.entries {
        let test = &index.tests[i];
        assigned.insert((test.path.clone(), test.runner.clone()));
        tests.push(
            json!({"id":test.id,"path":test.path,"native_id":test.native_id,
            "runner":test.runner,"line":test.line}),
        );
    }
    for path in &batch.paths {
        if !assigned.iter().any(|(p, _)| p == path) {
            assigned.insert((path.clone(), "unknown".into()));
        }
    }
    let methods = json!({"question":question("Q11"),"implementations":*IMPLEMENTATIONS});
    let work = json!({"path_runner_pairs":assigned,"tests":tests,"excerpts":excerpts});
    let reply = ctx
        .ask(
            &format!("Existing tests {}", ordinal + 1),
            include_str!("inspect.md"),
            &methods,
            &work,
            &schema(&assigned),
        )
        .await?;
    let mut review: Review = serde_json::from_value(reply)?;
    review.suites.retain_mut(|note| {
        if note.supported_by(&excerpts)
            && assigned.remove(&(note.path.clone(), note.runner.clone()))
        {
            true
        } else {
            review
                .gaps
                .push("Ignored an unassigned or unsubstantiated suite finding.".into());
            false
        }
    });
    for (path, runner) in assigned {
        review.gaps.push(format!(
            "No verified source references for {path} ({runner})."
        ));
    }
    Ok(review)
}

/// The model can enrich an observed suite, never create a test, set access
/// status, change native IDs, or assert a collected or executed result.
fn enrich(existing: &mut Existing, reviews: Vec<Review>) {
    let mut by_file: BTreeMap<_, _> = existing
        .suites
        .iter_mut()
        .map(|s| ((s.path.clone(), s.runner.clone()), s))
        .collect();
    fn reconcile(current: &mut String, observed: String) {
        if current == "unknown" {
            *current = observed;
        } else if observed != "unknown" && observed != *current {
            *current = "mixed".into();
        }
    }
    for review in reviews {
        existing.gaps.extend(review.gaps);
        for note in review.suites {
            let Some(suite) = by_file.get_mut(&(note.path, note.runner)) else {
                continue;
            };
            let ExistingSuite {
                implementation,
                owner,
                executor,
                fixtures,
                checks,
                limits,
                ..
            } = suite;
            reconcile(implementation, note.implementation);
            reconcile(owner, note.owner);
            reconcile(executor, note.executor);
            fixtures.extend(note.fixtures);
            let refs = note
                .evidence
                .iter()
                .map(|e| format!("{}:{}", e.path, e.line))
                .collect::<Vec<_>>()
                .join(", ");
            checks.extend(note.checks.into_iter().map(|s| format!("{s} [{refs}]")));
            limits.extend(note.limits);
            for list in [fixtures, checks, limits] {
                list.sort();
                list.dedup();
            }
        }
    }
}

/// Read the upstream source independently. Access denial takes precedence
/// over the presence or contents of any local checkout.
pub async fn inspect(ctx: &Stage) -> Result<Output> {
    ensure!(!ctx.stopped(), "Inspection stopped");
    let project = &ctx.project;
    let existing = if !project.inspect_tests || ctx.source.is_none() {
        Existing::unavailable(
            &project.name,
            &project.source_revision,
            !project.inspect_tests,
        )
    } else {
        ctx.progress(0, 0, "Locating existing tests and companion suites");
        let index = Arc::new(discover(ctx, false).await?);
        let mut work = batches(&index);
        let mut gaps = Vec::new();
        for batch in work.drain(ctx.remaining().min(work.len())..) {
            gaps.push(format!(
                "Source inventory only. Turn limit for {}.",
                batch.paths.join(", ")
            ));
        }
        let total = work.len();
        let mut findings = BTreeMap::new();
        {
            let mut jobs = stream::iter(work.into_iter().enumerate())
                .map(|(ordinal, batch)| {
                    let scan = index.clone();
                    async move {
                        let paths = batch.paths.join(", ");
                        (ordinal, paths, review(ctx, scan, ordinal, batch).await)
                    }
                })
                .buffer_unordered(project.parallel.max(1));
            let mut count = 0;
            while let Some((ordinal, paths, reply)) = jobs.next().await {
                ensure!(!ctx.stopped(), "Inspection stopped");
                match reply {
                    Ok(notes) => {
                        findings.insert(ordinal, notes);
                    }
                    Err(_) => gaps.push(format!(
                        "Could not analyze existing tests in {paths}. Static inventory retained."
                    )),
                }
                count += 1;
                ctx.progress(
                    count,
                    total,
                    format!("Inspected {count} of {total} test groups"),
                );
            }
        }
        let index = Arc::into_inner(index).expect("all workers completed");
        let mut result = Existing::from_inventory(&project.name, &project.source_revision, index)?;
        result.gaps.extend(gaps);
        enrich(&mut result, findings.into_values().collect());
        result
    };
    let mut output = Output {
        message: format!(
            "Existing test access {}. {} test candidates, {} local suites, {} companion references.",
            existing.access,
            existing.tests.len(),
            existing.suites.len(),
            existing.companions.len()
        ),
        gaps: existing.gaps.clone(),
        ..Default::default()
    };
    output.put_json(EXISTING_PATH, &existing)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use std::fs;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn withholding_access_suppresses_the_entire_test_scan() {
        let root = tempfile::tempdir().unwrap();
        let ctx = Stage::new(
            "inspect",
            Project::default(),
            Some(root.path().join("absent")),
            root.path().into(),
            String::new(),
            json!(null),
            Client::new(root.path()),
            5,
            mpsc::unbounded_channel().0,
        );
        let copy = ctx.clone();
        let output = tokio::spawn(async move { inspect(&copy).await })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(output.files.len(), 1);
        let parsed: Existing = serde_json::from_str(&output.files[EXISTING_PATH]).unwrap();
        assert_eq!(parsed.access, "withheld");
        assert_eq!(ctx.spent(), 0);
    }

    #[tokio::test]
    async fn authorized_scan_can_return_static_evidence_without_using_a_turn() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("test_login.py"),
            "def test_login():\n    assert login()\n",
        )
        .unwrap();
        let ctx = Stage::new(
            "inspect",
            Project {
                inspect_tests: true,
                ..Default::default()
            },
            Some(root.path().into()),
            root.path().join("no_test_repo_access"),
            String::new(),
            json!(null),
            Client::new(root.path()),
            0,
            mpsc::unbounded_channel().0,
        );
        let output = inspect(&ctx).await.unwrap();
        let parsed: Existing = serde_json::from_str(&output.files[EXISTING_PATH]).unwrap();
        assert_eq!(parsed.access, "source");
        assert!(parsed.suites.iter().any(|s| s.path == "test_login.py"));
        assert!(parsed.gaps.iter().any(|g| g.contains("Turn limit")));
    }

    #[test]
    fn suite_evidence_requires_a_visible_line_from_its_own_file() {
        let assigned = BTreeSet::from([("test_cart.py".into(), "pytest".into())]);
        let fields = &schema(&assigned)["properties"]["suites"]["items"]["properties"];
        assert_eq!(fields["path"]["enum"], json!(["test_cart.py"]));
        assert_eq!(fields["runner"]["enum"], json!(["pytest"]));
        assert_eq!(
            fields["evidence"]["items"]["properties"]["line"]["type"],
            "integer"
        );
        let excerpts = ["test_cart.py", "settings.py"].map(|path| Extract {
            path: path.into(),
            lines: BTreeMap::from([(5, "known".into())]),
            partial: true,
            continuations: BTreeMap::new(),
        });
        let mut note = Note {
            path: "test_cart.py".into(),
            evidence: serde_json::from_value(json!([
                {"path":"settings.py","line":5},{"path":"test_cart.py","line":4}
            ]))
            .unwrap(),
            ..Default::default()
        };
        assert!(!note.supported_by(&excerpts));
        assert_eq!(note.evidence.len(), 1);
        note.evidence.push(Location {
            path: note.path.clone(),
            line: 5,
        });
        assert!(note.supported_by(&excerpts));
    }

    #[test]
    fn review_does_not_change_test_identity_or_create_runtime_evidence() {
        let mut existing = Existing {
            suites: vec![ExistingSuite {
                path: "list.py".into(),
                runner: "pytest".into(),
                status: "source".into(),
                test_ids: vec!["source_id".into()],
                implementation: "unknown".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let note = Note {
            path: "list.py".into(),
            runner: "pytest".into(),
            implementation: "cli".into(),
            evidence: vec![Location {
                path: "list.py".into(),
                line: 9,
            }],
            checks: vec!["Lines match.".into()],
            ..Default::default()
        };
        let review = Review {
            suites: vec![note, Note::default()],
            ..Default::default()
        };
        enrich(&mut existing, vec![review]);
        assert_eq!(existing.suites.len(), 1);
        let suite = &existing.suites[0];
        assert_eq!(suite.test_ids, ["source_id"]);
        assert_eq!(suite.status, "source");
        assert_eq!(suite.implementation, "cli");
        assert_eq!(suite.checks, ["Lines match. [list.py:9]"]);
    }
}
