//! Select evidence for one batch. Only the backend constructs the file index.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use airstrike_assessment::{ASSESSMENT_PATH, Assessment, evidence::extract};
use airstrike_cases::{CASE_SCHEMA, Case, PROCEDURE_SCHEMA};
use airstrike_discovery::{Inventory, Options, scan};
use airstrike_harness::Stage;
use airstrike_methods::{IMPLEMENTATIONS, METHODS};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Assignment, Link};

pub const INSTRUCTIONS: &str = include_str!("designer.md");

/// Model records are strings inside the strict transport envelope so maps
/// like variant.inputs retain arbitrary product field names and typed values.
/// The normal case and procedure readers then validate the actual JSON.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub drafts: Vec<Draft>,
    pub procedures: Vec<String>,
    pub suites: Vec<Task>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub case_id: String,
    pub record: String,
    pub links: Vec<Link>,
    pub gap: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub suite_id: String,
    pub purpose: String,
    pub setup: String,
    pub boundary: String,
}

fn object(properties: Value) -> Value {
    let keys = properties.as_object().unwrap().keys().collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"properties":properties,"required":keys})
}

pub fn schema(batch: &[Assignment]) -> Value {
    let text = json!({"type":"string"});
    let list = json!({"type":"array","items":text});
    let link = object(json!({"obligation_id":text,"variant_ids":list,"check_ids":list}));
    let item = object(json!({
        "case_id":{"type":"string","enum":batch.iter().map(|x|&x.id).collect::<Vec<_>>()},
        "record":text,"links":{"type":"array","items":link},"gap":text
    }));
    let ids: BTreeSet<_> = batch.iter().map(|x| &x.suite_id).collect();
    let task = object(json!({
        "suite_id":{"type":"string","enum":ids},"purpose":text,"setup":text,"boundary":text
    }));
    object(json!({
        "drafts":{"type":"array","items":item},
        "suites":{"type":"array","items":task},
        "procedures":list
    }))
}

pub fn methods(batch: &[Assignment]) -> Result<Value> {
    let rows = batch
        .iter()
        .flat_map(|a| &a.obligations)
        .collect::<Vec<_>>();
    let methods: Vec<_> = METHODS
        .iter()
        .filter(|m| rows.iter().any(|r| r.method == m.id))
        .collect();
    let implementations: Vec<_> = IMPLEMENTATIONS
        .iter()
        .filter(|m| rows.iter().any(|r| r.implementation == m.id))
        .collect();
    Ok(json!({
        "methods":methods, "implementations":implementations,
        "case_schema":serde_json::from_str::<Value>(CASE_SCHEMA)?,
        "procedure_schema":serde_json::from_str::<Value>(PROCEDURE_SCHEMA)?
    }))
}

pub struct Evidence {
    assessment: Assessment,
    files: Inventory,
}

impl Evidence {
    /// Never authorize source reads using paths or checksums from a product
    /// workspace. Rebuild the blind manifest under the same path policy.
    pub fn load(ctx: &Stage) -> Result<Self> {
        let assessment: Assessment = ctx.json(ASSESSMENT_PATH)?;
        ensure!(
            assessment.schema_version == 1
                && assessment.source_revision == ctx.project.source_revision,
            "The assessment belongs to another source revision."
        );
        let files = match &ctx.source {
            None => Inventory::default(),
            Some(root) => scan(
                root,
                &Options {
                    blind: true,
                    include: ctx.project.include.clone(),
                    exclude: ctx.project.exclude.clone(),
                    ..Options::default()
                },
            )?,
        };
        Ok(Self { assessment, files })
    }

    /// Send every assigned observation and related open question. Only source
    /// excerpts share a byte allowance. Mark omitted evidence explicitly.
    pub fn work(
        &self,
        root: Option<&Path>,
        batch: &[Assignment],
        cases: &BTreeMap<String, Case>,
    ) -> Value {
        let items: Vec<_> = batch.iter().flat_map(|a| &a.obligations).collect();
        let previous: Vec<_> = batch.iter().filter_map(|a| cases.get(&a.id)).collect();
        let operations: Vec<_> = self
            .assessment
            .operations
            .iter()
            .filter(|op| items.iter().any(|o| o.operation_id == op.id))
            .collect();
        let answers: Vec<_> = self
            .assessment
            .answers
            .iter()
            .filter(|a| {
                a.subject == "product"
                    || operations
                        .iter()
                        .any(|op| a.subject == op.id || a.subject == op.area)
            })
            .collect();

        let mut anchors: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for location in items.iter().flat_map(|o| &o.evidence) {
            if let Some((path, number)) = location.rsplit_once(':')
                && !matches!(path, "input" | "notes" | "targets")
                && let Ok(line) = number.parse()
            {
                anchors.entry(path).or_default().insert(line);
            }
        }
        let mut sources = Vec::new();
        let mut omitted = Vec::new();
        let limit = 48_000 / anchors.len().max(1);
        for (path, lines) in anchors {
            let points: Vec<_> = lines.into_iter().collect();
            if let Some(root) = root
                && let Ok(section) = extract(root, &self.files, path, &points, limit)
            {
                sources.push(section);
            } else {
                omitted.push(path);
            }
        }
        json!({
            "assignments":batch,"prior_revisions":previous,"operations":operations,"answers":answers,
            "source_excerpts":sources,"omitted_sources":omitted
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_assessment::{Answer, Operation};
    use airstrike_planner::Obligation;

    fn work() -> Assignment {
        Assignment {
            id: "inspect-name".into(),
            suite_id: "names".into(),
            revision: 1,
            obligations: vec![Obligation {
                operation_id: "rename".into(),
                method: "example".into(),
                implementation: "direct".into(),
                evidence: vec![
                    "main.py:1".into(),
                    "test_private.py:1".into(),
                    "../elsewhere:1".into(),
                    "input:1".into(),
                    "notes:1".into(),
                    "targets:1".into(),
                ],
                ..Default::default()
            }],
        }
    }

    #[test]
    fn only_offer_the_assignment_and_selected_methods() {
        let batch = [work()];
        let contract = schema(&batch);
        assert_eq!(
            contract["properties"]["drafts"]["items"]["properties"]["case_id"]["enum"],
            json!(["inspect-name"])
        );
        let data = methods(&batch).unwrap();
        assert_eq!(data["methods"].as_array().unwrap().len(), 1);
        assert_eq!(data["implementations"][0]["id"], "direct");
        assert_eq!(data["case_schema"]["additionalProperties"], false);
    }

    #[test]
    fn restrict_reads_to_authorized_source_and_related_questions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("main.py"), "def rename(): pass").unwrap();
        std::fs::write(root.join("test_private.py"), "hidden_text").unwrap();
        let evidence = Evidence {
            assessment: Assessment {
                operations: vec![Operation {
                    id: "rename".into(),
                    area: "files".into(),
                    ..Default::default()
                }],
                answers: vec![
                    Answer {
                        subject: "files".into(),
                        unresolved: "Owner policy?".into(),
                        ..Default::default()
                    },
                    Answer {
                        subject: "media".into(),
                        answer: "Other answer".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            files: scan(root, &Options::default()).unwrap(),
        };
        let input = evidence.work(Some(root), &[work()], &BTreeMap::new());
        assert!(input.to_string().contains("def rename"));
        assert!(input.to_string().contains("Owner policy?"));
        assert!(!input.to_string().contains("hidden_text"));
        assert!(!input.to_string().contains("Other answer"));
        assert_eq!(input["omitted_sources"].as_array().unwrap().len(), 2);
    }
}
