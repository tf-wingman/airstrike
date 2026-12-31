//! Select evidence for one batch. Only the backend constructs the file index.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use airstrike_assessment::{
    Assessment,
    evidence::{add_task_sources, current_assessment, task_excerpts},
    interfaces::{add_entrypoints, declarations},
};
use airstrike_cases::{CASE_SCHEMA, Case, PROCEDURE_SCHEMA, Procedure};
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
    // The shared schema also permits pins to user-supplied fixtures and
    // rules. A new draft cannot create the assets it would reference.
    let mut case_schema: Value = serde_json::from_str(CASE_SCHEMA)?;
    case_schema["$defs"]["pins"] = json!({"const":{}});
    Ok(json!({
        "methods":methods, "implementations":implementations,
        "case_schema":case_schema,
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
        let assessment = current_assessment(ctx)?;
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
        let assigned = operations
            .iter()
            .flat_map(|op| &op.surface_ids)
            .chain(items.iter().flat_map(|row| &row.surface_ids))
            .collect();
        let command = items
            .iter()
            .any(|o| matches!(o.implementation.as_str(), "cli" | "package"));
        add_entrypoints(&self.files, &assigned, command, &mut anchors);
        add_task_sources(
            &self.files,
            &self.assessment,
            operations.iter().map(|op| op.id.as_str()),
            &mut anchors,
        );
        let (sources, omitted) = task_excerpts(root, &self.files, anchors, 48_000);
        json!({
            "assignments":batch,"prior_revisions":previous,"operations":operations,"answers":answers,
            "declarations":declarations(&operations, &self.files),
            "source_excerpts":sources,"omitted_sources":omitted
        })
    }
}

/// Repair a rejected handoff without allowing edits to the case descriptions,
/// selected actions, intent, setup or cleanup. Only the state links can change.
pub async fn repair_journey(
    ctx: &Stage,
    journey: &mut Procedure,
    cases: &[Case],
    problem: &str,
) -> Result<()> {
    let input = json!({"procedure":journey,"cases":cases,"error":problem});
    let text = json!({"type":"string"});
    let binding = object(json!({"input":text,"capture":text}));
    let step =
        object(json!({"before":text,"after":text,"bindings":{"type":"array","items":binding}}));
    let schema = object(json!({"steps":{"type":"array","items":step}}));
    const REPAIR: &str = "Correct only the state handoffs of the supplied journey. \
        Return one entry per original step in the same order. Set each before to the preceding after. \
        Use empty bindings for shared setup, state or outputs within a single case. \
        For a transfer across cases provide an input declared by that exact step and a live earlier \
        capture in the form 1.key (one-based position). Do not alter any case, assume a completed \
        action or drop cleanup.";
    let response = ctx
        .ask(
            &format!("correct-{}", journey.id),
            REPAIR,
            &Value::Null,
            &input,
            &schema,
        )
        .await?;
    apply_handoffs(journey, cases, response)
}

fn apply_handoffs(journey: &mut Procedure, cases: &[Case], response: Value) -> Result<()> {
    #[derive(Deserialize)]
    struct Binding {
        input: String,
        capture: String,
    }
    #[derive(Deserialize)]
    struct Handoff {
        before: String,
        after: String,
        bindings: Vec<Binding>,
    }
    let mut candidate = journey.clone();
    let steps: Vec<Handoff> = serde_json::from_value(response["steps"].clone())?;
    ensure!(
        steps.len() == candidate.steps.len(),
        "Keep every original journey step."
    );
    for (step, new) in candidate.steps.iter_mut().zip(steps) {
        step.before = new.before;
        step.after = new.after;
        step.bindings.clear();
        for link in new.bindings {
            ensure!(
                step.bindings.insert(link.input, link.capture).is_none(),
                "Repeated binding for one input."
            );
        }
    }
    candidate.validate(cases)?;
    *journey = candidate;
    Ok(())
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
    fn repair_state_references_without_changing_case_or_action_ids() {
        let (_, record, _) = crate::family::tests::fixture();
        let cases = [Case::parse(&record.to_string()).unwrap()];
        let mut journey: Procedure = serde_json::from_value(json!({
            "schema_version":1,"id":"journey-rename","revision":1,"title":"Rename as viewer",
            "interface":"CLI","outcome":"Name unchanged","setup":"Disposable file",
            "cleanup":"Delete the file","steps":[
               {"case_id":"rename","revision":2,"variant_id":"viewer","step_id":"rename","before":"ready","after":"refused"},
               {"case_id":"rename","revision":2,"variant_id":"viewer","step_id":"read","before":"refused","after":"verified","bindings":{"destination":"1.name"}}
            ]
        })).unwrap();
        assert!(journey.validate(&cases).is_err());
        let prior = journey.clone();
        assert!(apply_handoffs(&mut journey, &cases, json!({"steps":[]})).is_err());
        assert_eq!(journey, prior);
        let fixed = json!({"steps":[
            {"before":"ready","after":"refused","bindings":[]},
            {"before":"refused","after":"verified","bindings":[]}
        ]});
        apply_handoffs(&mut journey, &cases, fixed).unwrap();
        journey.validate(&cases).unwrap();
        assert_eq!(journey.steps[1].step_id, "read");
        assert_eq!(journey.cleanup, prior.cleanup);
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
        assert_eq!(data["case_schema"]["$defs"]["pins"]["const"], json!({}));
    }

    #[test]
    fn property_turns_only_receive_their_own_generation_fields() {
        let mut property = work();
        property.obligations[0].method = "property".into();
        let data = methods(&[property]).unwrap();
        let mut params = data["methods"][0]["example"].clone();
        airstrike_methods::validate("property", "direct", &params).unwrap();
        params["selection"] = json!("sample");
        assert!(airstrike_methods::validate("property", "direct", &params).is_err());
    }

    #[test]
    fn designer_can_resolve_a_public_interface_outside_the_operation_citations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("labels.rs"), "pub fn rename(name: &str) -> usize {\n    name.len()\n}\n#[cfg(test)]\nmod tests { fn withheld() {} }").unwrap();
        std::fs::write(root.join("other.rs"), "pub fn unrelated() {}").unwrap();
        let files = scan(root, &Options::default()).unwrap();
        let surface = files.surfaces.iter().find(|s| s.name == "rename").unwrap();
        let operation = Operation {
            id: "rename".into(),
            surface_ids: vec![surface.id.clone()],
            ..Default::default()
        };
        let evidence = Evidence {
            assessment: Assessment {
                operations: vec![operation],
                ..Default::default()
            },
            files,
        };
        let input = evidence.work(Some(root), &[work()], &BTreeMap::new());
        assert_eq!(input["declarations"]["assigned"][0]["symbol"], "rename");
        let excerpts = input["source_excerpts"].to_string();
        assert!(excerpts.contains("name.len()"));
        assert!(!excerpts.contains("withheld") && !excerpts.contains("unrelated"));
    }

    #[test]
    fn restrict_reads_to_authorized_source_and_related_questions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("main.py"), "def rename(): pass").unwrap();
        std::fs::write(root.join("limits.py"), "MAX_NAME = 23").unwrap();
        std::fs::write(root.join("internal.py"), "outside_policy").unwrap();
        std::fs::write(root.join("other.py"), "unrelated_rule").unwrap();
        std::fs::write(root.join("test_private.py"), "hidden_text").unwrap();
        let evidence = Evidence {
            assessment: Assessment {
                operations: vec![Operation {
                    id: "rename".into(),
                    area: "files".into(),
                    questions: vec!["Q3".into()],
                    ..Default::default()
                }],
                answers: vec![
                    Answer {
                        subject: "rename".into(),
                        question_id: "Q3".into(),
                        evidence: vec![
                            "internal.py:1".into(),
                            "limits.py:999".into(),
                            "limits.py:1".into(),
                        ],
                        ..Default::default()
                    },
                    Answer {
                        subject: "files".into(),
                        question_id: "Q3".into(),
                        evidence: vec!["other.py:1".into()],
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
            files: scan(
                root,
                &Options {
                    exclude: vec!["internal.py".into()],
                    ..Options::default()
                },
            )
            .unwrap(),
        };
        let input = evidence.work(Some(root), &[work()], &BTreeMap::new());
        assert!(input.to_string().contains("def rename"));
        assert!(input.to_string().contains("MAX_NAME = 23"));
        assert!(!input.to_string().contains("outside_policy"));
        assert!(!input.to_string().contains("unrelated_rule"));
        assert!(input.to_string().contains("Owner policy?"));
        assert!(!input.to_string().contains("hidden_text"));
        assert!(!input.to_string().contains("Other answer"));
        assert_eq!(input["omitted_sources"].as_array().unwrap().len(), 2);
    }
}
