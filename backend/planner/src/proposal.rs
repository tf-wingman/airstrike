//! Model proposals never supply source links, case IDs, budget decisions or completion status.
use crate::Obligation;
use airstrike_assessment::Operation;
use airstrike_discovery::ExistingTest;
use airstrike_methods::{IMPLEMENTATIONS, METHODS};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const CONDITIONS: &[&str] = &[
    "include",
    "exclude",
    "defer",
    "defer_unreliable",
    "needs_decision",
];

fn references<'a>(keys: impl Iterator<Item = &'a String>) -> Value {
    let ids: BTreeSet<_> = keys.collect();
    if ids.is_empty() {
        json!({"type":"array","items":{"type":"string"},"maxItems":0})
    } else {
        json!({"type":"array","items":{"type":"string","enum":ids}})
    }
}

/// Strict output contract for one assignment, restricted to its authorized references.
pub fn schema(
    operations: &[&Operation],
    offered: &[&ExistingTest],
    prior: &[&Obligation],
) -> Value {
    let observation_ids: BTreeSet<_> = IMPLEMENTATIONS
        .iter()
        .flat_map(|entry| &entry.observations)
        .collect();
    let mut fields = json!({
        "operation_id": {"type":"string","enum": operations.iter().map(|op| &op.id).collect::<Vec<_>>()},
        "method": {"type":"string","enum": METHODS.iter().map(|m| m.id.as_str()).chain([""]).collect::<Vec<_>>()},
        "implementation": {"type":"string","description":"The catalog implementation needed to expose the failure in the intended setup. Record missing access or a missing fixture separately.","enum": IMPLEMENTATIONS.iter().map(|m| m.id.as_str()).chain([""]).collect::<Vec<_>>()},
        "observations": {"type":"array","description":"Catalog IDs supported by the chosen implementation. For CLI stdout, stderr and exit status use output.","items":{"type":"string","enum":observation_ids}},
        "observation": {"type":"string","description":"What to inspect and when. Describe the observation in plain words."},
        "existing_tests": references(offered.iter().map(|t| &t.id)),
        "decision": {"type":"string","enum":CONDITIONS},
        "required": {"type":"boolean","description":"True when this behavior must be verified. Applies to both old and new obligations, including blocked work. Independent of user acceptance."},
        "direct_impact": {"type":"boolean"},
        "consequence": {"type":"integer","enum":[1,2,3,4,5]},
        "estimate_secs": {"type":["integer","null"],"description":"Whole family runner time with the intended prerequisites, including setup and cleanup. Exclude development time to build a missing hook."}
    });
    for field in [
        "suite",
        "actor",
        "variant",
        "initial_state",
        "event",
        "expected",
        "prohibited",
        "risk",
        "boundary",
        "purpose",
        "reason",
        "activate_when",
        "owner",
        "repair_reference",
    ] {
        fields[field] = json!({"type":"string"});
    }
    fields["purpose"]["description"] = json!(
        "When or why to run this check, such as change review, integration or release. Put priority in required."
    );
    let required: Vec<_> = fields.as_object().unwrap().keys().collect();
    json!({
        "type":"object", "additionalProperties":false, "required":["obligations","reuse"],
        "properties":{"reuse":references(prior.iter().map(|o| &o.id)),"obligations":{"type":"array","items":{
            "type":"object", "additionalProperties":false,
            "properties":fields, "required":required
        }}}
    })
}

/// Validate rows independently. An invalid proposal must not remove valid checks for other tasks.
pub fn validate(
    response: Value,
    operations: &[&Operation],
    offered: &[&ExistingTest],
    decisions: &[&str],
    prior: &[&Obligation],
) -> Result<(Vec<Obligation>, Vec<String>)> {
    let mut accepted = Vec::new();
    let mut gaps = Vec::new();
    for id in response["reuse"].as_array().into_iter().flatten() {
        let old = prior.iter().copied().find(|row| {
            id == &row.id
                && row.id == row.identity()
                && row.decision == "include"
                && operations.iter().any(|op| op.id == row.operation_id)
                && row
                    .existing_tests
                    .iter()
                    .all(|test| offered.iter().any(|item| item.id == *test))
        });
        if let Some(row) = old {
            accepted.push(row.clone());
        } else {
            gaps.push("Skipped a prior obligation outside the current assignment.".into());
        }
    }
    let rows = response
        .get("obligations")
        .and_then(Value::as_array)
        .context("Expected an array of scope obligations.")?;
    for (index, row) in rows.iter().enumerate() {
        match validate_one(row.clone(), operations, offered, decisions) {
            Ok(proposal) => accepted.push(proposal),
            Err(error) => gaps.push(format!("Skipped scope proposal {}. {error}", index + 1)),
        }
    }
    for op in operations {
        if !accepted.iter().any(|row| row.operation_id == op.id) {
            gaps.push(format!("No valid scope decision for {}.", op.id));
        }
    }
    Ok((accepted, gaps))
}

fn validate_one(
    mut row: Value,
    operations: &[&Operation],
    offered: &[&ExistingTest],
    decisions: &[&str],
) -> Result<Obligation> {
    let id = row["operation_id"]
        .as_str()
        .context("Missing operation ID.")?;
    let op = operations
        .iter()
        .find(|op| op.id == id)
        .context("Operation outside this assignment.")?;
    for (name, value) in [
        ("id", json!("")),
        ("facts_key", json!("")),
        ("surface_ids", json!(op.surface_ids)),
        ("evidence", json!(op.evidence)),
        ("selected", json!(false)),
        ("selection_reason", json!("")),
    ] {
        ensure!(row.get(name).is_none(), "The planner cannot set {name}.");
        row[name] = value;
    }
    let mut res: Obligation = serde_json::from_value(row)?;
    ensure!(
        CONDITIONS.contains(&res.decision.as_str()),
        "Invalid scope decision."
    );
    ensure!(!res.reason.trim().is_empty(), "A scope reason is required.");
    ensure!(
        (1..=5).contains(&res.consequence),
        "Consequence must be 1–5."
    );
    ensure!(
        res.existing_tests
            .iter()
            .all(|id| offered.iter().any(|test| test.id == *id)),
        "Unknown or unauthorized upstream test."
    );
    if matches!(res.decision.as_str(), "defer" | "defer_unreliable") {
        // A worker cannot assign responsibility or invent a repair ticket.
        let stated =
            |text: &str| !text.trim().is_empty() && decisions.iter().any(|d| d.contains(text));
        let unreliable = res.decision == "defer_unreliable" || !res.repair_reference.is_empty();
        if !stated(&res.owner) {
            res.owner.clear();
        }
        if !stated(&res.repair_reference) {
            res.repair_reference.clear();
        }
        if res.owner.is_empty()
            || res.activate_when.trim().is_empty()
            || (unreliable && res.repair_reference.is_empty())
        {
            res.decision = "needs_decision".into();
            let required = if unreliable {
                "an owner, repair reference and return condition"
            } else {
                "an owner and return condition"
            };
            res.reason = format!("Deferral needs {required}. {}", res.reason);
        } else {
            res.decision = "defer".into();
        }
    } else {
        res.owner.clear();
        res.repair_reference.clear();
    }
    if res.decision == "exclude" {
        ensure!(
            !res.required && !res.evidence.is_empty(),
            "Exclusion requires evidence and cannot silently remove required work."
        );
    }
    if res.decision == "include" {
        ensure!(
            [
                &res.suite,
                &res.actor,
                &res.variant,
                &res.initial_state,
                &res.event,
                &res.observation,
                &res.risk,
                &res.boundary,
                &res.purpose
            ]
            .iter()
            .all(|s| !s.trim().is_empty()),
            "An included check needs conditions, observation, risk, boundary and purpose."
        );
        if res.expected.trim().is_empty()
            || res.evidence.is_empty()
            || matches!(op.basis.as_str(), "conflicting" | "unknown" | "")
        {
            res.decision = "needs_decision".into();
            res.reason = format!("No agreed expectation for {}. {}", op.id, res.reason);
            res.activate_when =
                "Supply the missing expectation or resolve the disagreement.".into();
        } else if op.basis == "current behavior" {
            res.reason = format!("Current behavior. {}", res.reason);
        }
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal() -> Value {
        json!({
            "operation_id":"op_1","suite":"Rename","actor":"Owner","variant":"normal",
            "initial_state":"Draft","event":"Save","observation":"New reader",
            "expected":"Final","prohibited":"Unrelated changes","risk":"Silent loss",
            "boundary":"service","method":"example","implementation":"service",
            "observations":["saved"],"purpose":"merge","existing_tests":[],
            "decision":"include","required":true,"consequence":4,"direct_impact":true,
            "estimate_secs":2,"reason":"Check the new name after saving.","activate_when":"",
            "owner":"","repair_reference":""
        })
    }

    #[test]
    fn contract_requires_every_model_field_except_backend_facts() {
        let op = Operation {
            id: "op_1".into(),
            ..Default::default()
        };
        let contract = schema(&[&op], &[], &[]);
        let item = &contract["properties"]["obligations"]["items"];
        let keys: Vec<_> = proposal().as_object().unwrap().keys().cloned().collect();
        assert_eq!(item["required"], json!(keys));
        assert_eq!(item["additionalProperties"], false);
        assert_eq!(item["properties"]["operation_id"]["enum"], json!(["op_1"]));
        assert_eq!(item["properties"]["existing_tests"]["maxItems"], 0);
        assert_eq!(contract["properties"]["reuse"]["maxItems"], 0);
        let offered = ExistingTest {
            id: "test_a".into(),
            ..Default::default()
        };
        let prior = Obligation {
            id: "obl_b".into(),
            ..Default::default()
        };
        let populated = schema(&[&op], &[&offered], &[&prior]);
        let props = &populated["properties"];
        assert_eq!(props["reuse"]["items"]["enum"], json!(["obl_b"]));
        let refs = &props["obligations"]["items"]["properties"]["existing_tests"];
        assert_eq!(refs["items"]["enum"], json!(["test_a"]));
    }

    #[test]
    fn observation_ids_restrict_prose_to_the_checkpoint_and_preserve_cli_variants() {
        let op = Operation {
            id: "op_1".into(),
            basis: "contract".into(),
            evidence: vec!["spec:2".into()],
            ..Default::default()
        };
        let contract = schema(&[&op], &[], &[]);
        let fields = &contract["properties"]["obligations"]["items"]["properties"];
        let ids = fields["observations"]["items"]["enum"].as_array().unwrap();
        let checkpoint =
            "At process completion, capture and assert exact stdout, stderr, and return code.";
        assert_eq!(fields["observation"]["type"], "string");
        for id in ["output", "return", "state"] {
            assert!(ids.contains(&json!(id)));
        }
        for prose in [
            checkpoint,
            "return: inspect status immediately on normal return.",
            "state: independently reread the file.",
        ] {
            assert!(!ids.contains(&json!(prose)));
        }
        let rows: Vec<_> = ["normal", "blank", "extra", "missing", "trimmed"]
            .into_iter()
            .map(|variant| {
                let mut row = proposal();
                row["variant"] = json!(variant);
                row["observation"] = json!(checkpoint);
                row["observations"] = json!(["output"]);
                row["implementation"] = json!("cli");
                row["boundary"] = json!("process");
                row
            })
            .collect();
        let (proposals, gaps) = validate(
            json!({"obligations":rows,"reuse":[]}),
            &[&op],
            &[],
            &[],
            &[],
        )
        .unwrap();
        let plan = crate::select("source", "tests", 3, 60, proposals, gaps);
        assert_eq!(plan.selected.len(), 5);
        assert!(plan.gaps.is_empty());
    }

    #[test]
    fn reject_provenance_injection_and_preserve_other_valid_checks() {
        let op = Operation {
            id: "op_1".into(),
            basis: "contract".into(),
            surface_ids: vec!["surface".into()],
            evidence: vec!["spec:2".into()],
            ..Default::default()
        };
        let another = Operation {
            id: "op_2".into(),
            ..Default::default()
        };
        let mut forged = proposal();
        forged["evidence"] = json!(["made-up"]);
        let mut hidden = proposal();
        hidden["existing_tests"] = json!(["test_not_offered"]);
        let mut foreign = proposal();
        foreign["operation_id"] = json!("op_other");
        let (records, gaps) = validate(
            json!({"obligations":[proposal(),forged,hidden,foreign]}),
            &[&op, &another],
            &[],
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].evidence, ["spec:2"]);
        assert_eq!(records[0].surface_ids, ["surface"]);
        assert_eq!(gaps.len(), 4);
        assert!(gaps.iter().any(|s| s.contains("op_2")));
    }

    #[test]
    fn unresolved_claims_stay_visible_without_becoming_executable() {
        let op = Operation {
            id: "op_1".into(),
            basis: "conflicting".into(),
            evidence: vec!["spec:2".into()],
            ..Default::default()
        };
        let row = validate_one(proposal(), &[&op], &[], &[]).unwrap();
        assert_eq!(row.decision, "needs_decision");
        assert!(row.required);
    }

    #[test]
    fn temporary_exclusion_requires_an_assigned_owner_and_real_repair_reference() {
        let op = Operation {
            id: "op_1".into(),
            ..Default::default()
        };
        let mut row = proposal();
        row["decision"] = json!("defer_unreliable");
        row["owner"] = json!("Storage team");
        row["repair_reference"] = json!("issue-48");
        row["activate_when"] = json!("When the setup race is fixed.");
        let missing = validate_one(row.clone(), &[&op], &[], &["Storage team"]).unwrap();
        assert_eq!(missing.decision, "needs_decision");
        assert!(missing.repair_reference.is_empty());
        let approved = validate_one(row, &[&op], &[], &["Storage team owns issue-48."]).unwrap();
        assert_eq!(approved.decision, "defer");
        assert_eq!(approved.repair_reference, "issue-48");
        assert!(approved.required);
    }
}
