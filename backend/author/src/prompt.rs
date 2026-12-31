//! Authorize source excerpts against a new snapshot index. Scope, case and
//! file references from Git select evidence but cannot extend read access.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use airstrike_assessment::{
    Assessment,
    evidence::{add_task_sources, current_assessment, extract},
    interfaces::{add_entrypoints, declarations},
};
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

#[derive(Default)]
pub struct Evidence {
    files: Inventory,
    assessment: Assessment,
}

pub fn index(ctx: &Stage) -> Result<Evidence> {
    let Some(root) = &ctx.source else {
        return Ok(Evidence::default());
    };
    let files = scan(
        root,
        &Options {
            blind: !ctx.project.inspect_tests,
            include: ctx.project.include.clone(),
            exclude: ctx.project.exclude.clone(),
            ..Options::default()
        },
    )?;
    // An older workspace can have cases without a matching assessment.
    // In that case keep the original case and plan evidence only.
    let assessment = current_assessment(ctx).unwrap_or_default();
    Ok(Evidence { files, assessment })
}

/// Keep complete case families, including their unresolved and manual claims.
/// Share only the source excerpt allowance across files. Include the nearest
/// package entry points so a writer can use the actual product interface.
pub fn work(
    root: Option<&Path>,
    evidence: &Evidence,
    plan: &Plan,
    batch: &[&Assignment],
    errors: &BTreeMap<String, String>,
) -> Value {
    let index = &evidence.files;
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
    let operations: Vec<_> = evidence
        .assessment
        .operations
        .iter()
        .filter(|op| obligations.iter().any(|o| o.operation_id == op.id))
        .collect();
    let surfaces: BTreeSet<_> = operations
        .iter()
        .flat_map(|op| &op.surface_ids)
        .chain(obligations.iter().flat_map(|o| &o.surface_ids))
        .collect();
    add_entrypoints(index, &surfaces, &mut anchors);
    add_task_sources(
        index,
        &evidence.assessment,
        obligations.iter().map(|o| o.operation_id.as_str()),
        &mut anchors,
    );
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
        "declarations":declarations(&operations, index),
        "source_excerpts":excerpts, "unavailable_source_count":omitted,
        "correct_these_errors":correction
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignment::tests::sample;
    use airstrike_assessment::{ASSESSMENT_PATH, Answer, Operation};
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use airstrike_planner::{Budget, Obligation};

    #[test]
    fn only_use_question_sources_from_a_matching_assessment() {
        let tests = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let ctx = Stage::new(
            "implement",
            Project {
                source_revision: "current".into(),
                ..Default::default()
            },
            Some(source.path().into()),
            tests.path().into(),
            String::new(),
            Value::Null,
            Client::new(tests.path()),
            0,
            tokio::sync::mpsc::unbounded_channel().0,
        );
        let path = tests.path().join(ASSESSMENT_PATH);
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        assert!(index(&ctx).unwrap().assessment.answers.is_empty());
        for (schema_version, rev, expected) in [(1, "old", 0), (2, "current", 0), (1, "current", 1)]
        {
            let saved = Assessment {
                schema_version,
                source_revision: rev.into(),
                answers: vec![Answer::default()],
                ..Default::default()
            };
            std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
            assert_eq!(index(&ctx).unwrap().assessment.answers.len(), expected);
        }
    }

    #[test]
    fn retain_exact_cases_but_omit_unpermitted_evidence() {
        let root = tempfile::tempdir().unwrap();
        let file = |name: &str, value: &str| std::fs::write(root.path().join(name), value).unwrap();
        file("catalog.py", "def save(title): return title");
        file(
            "adapter.rs",
            "pub fn store(title: &str) -> usize {\n    title.len()\n}",
        );
        file(
            "test_catalog.py",
            "def test_save(): raise Exception('hidden-test')",
        );
        file("forbidden.py", "never-read");
        file("policy.py", "MAX_TITLE = 17");
        file("private.py", "out_of_scope");
        file("other.py", "other_product_question");
        let index = scan(
            root.path(),
            &Options {
                exclude: vec!["forbidden.py".into(), "private.py".into()],
                ..Options::default()
            },
        )
        .unwrap();
        let store = index
            .surfaces
            .iter()
            .find(|s| s.name == "store")
            .unwrap()
            .id
            .clone();
        let evidence = Evidence {
            files: index,
            assessment: Assessment {
                schema_version: 1,
                source_revision: "commit".into(),
                operations: vec![Operation {
                    id: "save".into(),
                    surface_ids: vec![store],
                    questions: vec!["Q3".into()],
                    ..Default::default()
                }],
                answers: vec![
                    Answer {
                        subject: "save".into(),
                        question_id: "Q3".into(),
                        evidence: vec!["private.py:1".into(), "policy.py:1".into()],
                        ..Default::default()
                    },
                    Answer {
                        subject: "product".into(),
                        question_id: "Q3".into(),
                        evidence: vec!["other.py:1".into()],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        };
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
                operation_id: "save".into(),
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
        let data = work(
            Some(root.path()),
            &evidence,
            &plan,
            &[&job],
            &BTreeMap::new(),
        );
        assert_eq!(data["assignments"][0]["case"], json!(job.case));
        assert_eq!(data["unavailable_source_count"], 2);
        assert_eq!(data["obligations"][0]["purpose"], "Save and read back");
        assert!(!data.to_string().contains("prior-private-test"));
        assert!(!data.to_string().contains("confidential-example"));
        assert!(!data.to_string().contains("test_catalog.py"));
        assert!(!data.to_string().contains("forbidden.py"));
        assert!(data.to_string().contains("def save(title)"));
        assert_eq!(data["declarations"]["assigned"][0]["symbol"], "store");
        assert!(data["source_excerpts"].to_string().contains("title.len()"));
        assert!(data.to_string().contains("MAX_TITLE = 17"));
        assert!(!data.to_string().contains("out_of_scope"));
        assert!(!data.to_string().contains("other_product_question"));
        assert!(!data.to_string().contains("hidden-test"));
        assert!(!data.to_string().contains("never-read"));
        assert_eq!(methods(&[&job])["methods"][0]["id"], "example");
    }
}
