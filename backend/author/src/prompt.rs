//! Authorize source excerpts against a new snapshot index. Scope, case and
//! file references from Git select evidence but cannot extend read access.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use airstrike_assessment::evidence::extract;
use airstrike_discovery::{Inventory, Options, redact, scan};
use airstrike_harness::Stage;
use airstrike_methods::{IMPLEMENTATIONS, METHODS};
use airstrike_planner::Plan;
use anyhow::Result;
use serde_json::{Value, json};

use crate::Assignment;

pub const INSTRUCTIONS: &str = include_str!("writer.md");

pub fn methods(batch: &[&Assignment]) -> Value {
    let methods: Vec<_> = METHODS
        .iter()
        .filter(|m| batch.iter().any(|job| job.case.method == m.id))
        .collect();
    let implementations: Vec<_> = IMPLEMENTATIONS
        .iter()
        .filter(|m| batch.iter().any(|job| job.case.implementation == m.id))
        .collect();
    json!({"methods":methods,"implementations":implementations})
}

pub fn index(ctx: &Stage) -> Result<Inventory> {
    let Some(root) = &ctx.source else {
        return Ok(Inventory::default());
    };
    scan(
        root,
        &Options {
            blind: !ctx.project.inspect_tests,
            include: ctx.project.include.clone(),
            exclude: ctx.project.exclude.clone(),
            ..Options::default()
        },
    )
}

/// Keep complete case families, including their unresolved and manual claims.
/// Share only the source excerpt allowance across files. Include the nearest
/// package entry points so a writer can use the actual product interface.
pub fn work(
    root: Option<&Path>,
    index: &Inventory,
    plan: &Plan,
    batch: &[&Assignment],
    errors: &BTreeMap<String, String>,
) -> Value {
    let mut ids: BTreeSet<_> = batch
        .iter()
        .flat_map(|a| a.case.obligation_ids.iter().map(String::as_str))
        .collect();
    // Source IDs supply evidence to the writer only. A journey has its own
    // observations and never inherits a source case's coverage.
    for job in batch.iter().filter(|a| a.case.id.starts_with("journey.")) {
        if let Some(sources) = job.case.variants[0].inputs["journey_sources"].as_array() {
            for source in sources {
                if let Some(links) = source["obligation_ids"].as_array() {
                    ids.extend(links.iter().filter_map(Value::as_str));
                }
            }
        }
    }
    let obligations: Vec<_> = plan
        .obligations
        .iter()
        .filter(|o| ids.contains(o.id.as_str()) && o.selected)
        .collect();
    let existing: BTreeSet<_> = obligations.iter().flat_map(|o| &o.existing_tests).collect();
    let upstream: Vec<_> = index
        .tests
        .iter()
        .filter(|t| !index.blind && existing.contains(&t.id))
        .collect();
    let mut anchors = BTreeMap::<&str, BTreeSet<usize>>::new();
    for reference in obligations.iter().flat_map(|o| &o.evidence) {
        if let Some((path, n)) = reference.rsplit_once(':')
            && !matches!(path, "input" | "notes" | "targets")
            && let Ok(line) = n.parse()
        {
            anchors.entry(path).or_default().insert(line);
        }
    }
    for t in &upstream {
        anchors.entry(&t.path).or_default().insert(t.line);
    }
    let surfaces: BTreeSet<_> = obligations.iter().flat_map(|o| &o.surface_ids).collect();
    for surface in &index.surfaces {
        if surfaces.contains(&surface.id) {
            anchors
                .entry(&surface.path)
                .or_default()
                .insert(surface.line);
        }
    }
    let entrypoints: Vec<_> = index
        .files
        .iter()
        .filter(|file| {
            let path = Path::new(&file.path);
            let dir = path.parent().unwrap_or(Path::new(""));
            (file.kind == "manifest"
                || matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some("main.rs" | "lib.rs" | "__init__.py" | "index.ts" | "main.py")
                ))
                && anchors.keys().any(|name| Path::new(name).starts_with(dir))
        })
        .map(|f| f.path.as_str())
        .collect();
    for path in entrypoints.into_iter().take(12) {
        anchors.entry(path).or_default().insert(1);
    }
    let limit = 80_000 / anchors.len().max(1);
    let mut excerpts = vec![];
    let mut omitted = 0;
    for (path, lines) in anchors {
        let points: Vec<_> = lines.into_iter().collect();
        if let Some(root) = root
            && let Ok(section) = extract(root, index, path, &points, limit)
        {
            excerpts.push(section);
        } else {
            omitted += 1;
        }
    }
    // A saved scope can predate a change to inspection permission. Expose
    // only current, authorized candidates and the relevant product intent.
    let intent: Vec<_> = obligations
        .iter()
        .map(|o| {
            json!({
                "id":o.id, "purpose":redact(&o.purpose), "prohibited":redact(&o.prohibited),
                "risk":redact(&o.risk), "reason":redact(&o.reason)
            })
        })
        .collect();
    let correction: BTreeMap<_, _> = batch
        .iter()
        .filter_map(|a| errors.get_key_value(&a.case.id))
        .collect();
    json!({
        "assignments":batch, "source_revision":plan.source_revision,
        "obligations":intent, "upstream_candidates":upstream,
        "source_excerpts":excerpts, "unavailable_source_count":omitted,
        "correct_these_errors":correction
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignment::tests::sample;
    use airstrike_planner::{Budget, Obligation};

    #[test]
    fn retain_exact_cases_but_omit_unpermitted_evidence() {
        let root = tempfile::tempdir().unwrap();
        let file = |name: &str, value: &str| std::fs::write(root.path().join(name), value).unwrap();
        file("catalog.py", "def save(title): return title");
        file(
            "test_catalog.py",
            "def test_save(): raise Exception('hidden-test')",
        );
        file("forbidden.py", "never-read");
        let index = scan(
            root.path(),
            &Options {
                exclude: vec!["forbidden.py".into()],
                ..Options::default()
            },
        )
        .unwrap();
        let plan = Plan {
            schema_version: 1,
            inputs_sha256: None,
            source_revision: "commit".into(),
            test_revision: "design".into(),
            catalog_version: 1,
            budget: Budget {
                max_cases: 10,
                runner_secs: 10,
                estimated_secs: 5,
                unpriced: 0,
            },
            obligations: vec![Obligation {
                id: "keep".into(),
                selected: true,
                purpose: "Save and read back".into(),
                reason: "password = confidential-example".into(),
                existing_tests: vec!["prior-private-test".into()],
                evidence: vec![
                    "catalog.py:1".into(),
                    "test_catalog.py:1".into(),
                    "forbidden.py:1".into(),
                ],
                ..Obligation::default()
            }],
            selected: vec!["keep".into()],
            required_obligations: vec![],
            gaps: vec![],
        };
        let mut case = sample();
        case.obligation_ids = vec!["keep".into()];
        let job = Assignment::prepare(case, &[], |_| unreachable!()).unwrap();
        let data = work(Some(root.path()), &index, &plan, &[&job], &BTreeMap::new());
        assert_eq!(data["assignments"][0]["case"], json!(job.case));
        assert_eq!(data["unavailable_source_count"], 2);
        assert_eq!(data["obligations"][0]["purpose"], "Save and read back");
        assert!(!data.to_string().contains("prior-private-test"));
        assert!(!data.to_string().contains("confidential-example"));
        assert!(!data.to_string().contains("test_catalog.py"));
        assert!(!data.to_string().contains("forbidden.py"));
        assert!(data.to_string().contains("def save(title)"));
        assert!(!data.to_string().contains("hidden-test"));
        assert!(!data.to_string().contains("never-read"));
        assert_eq!(methods(&[&job])["methods"][0]["id"], "example");
    }
}
