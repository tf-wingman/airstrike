//! A worker can suggest an investigation. Only its typed review category
//! influences the versioned recommendation. Free text stays in the workflow.
use super::{
    evidence::Issue,
    impact::{Design, Review},
};
use airstrike_cases::Case;
use airstrike_discovery::redact;
use airstrike_runner::Outcome;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const INSTRUCTIONS: &str = include_str!("diagnose.md");

pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["items"],"properties":{
    "items":{"type":"array","items":{"type":"object","additionalProperties":false,
        "required":["item","category","omission","interpretation"],"properties":{
            "item":{"type":"integer"},
            "category":{"type":"string","enum":["product_defect","test_defect","environment_limitation","specification_error","insufficient_evidence"]},
            "omission":{"type":"string","enum":["none","missing_operation","dependency","unsupported_exclusion","budget","unknown"]},
            "interpretation":{"type":"string"}
        }}}}})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    items: Vec<Interpretation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interpretation {
    item: usize,
    category: Category,
    omission: Omission,
    interpretation: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    ProductDefect,
    TestDefect,
    EnvironmentLimitation,
    SpecificationError,
    InsufficientEvidence,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Omission {
    None,
    MissingOperation,
    Dependency,
    UnsupportedExclusion,
    Budget,
    Unknown,
}

impl Category {
    fn review(&self) -> (&'static str, &'static str) {
        match self {
            Self::ProductDefect => (
                "Possible product defect",
                "Compare the promised effect on a supported baseline and the affected branch.",
            ),
            Self::TestDefect => (
                "Possible test defect",
                "Verify the native binding, assertion position, fixture lifetime and cleanup.",
            ),
            Self::EnvironmentLimitation => (
                "Possible environment limitation",
                "Confirm the target build and the required capabilities with the owner.",
            ),
            Self::SpecificationError => (
                "Possible specification error",
                "Reconcile the case with the authoritative contract before revising any expectation.",
            ),
            Self::InsufficientEvidence => (
                "Insufficient evidence",
                "Identify the first missing observation and obtain independent evidence.",
            ),
        }
    }
}

impl Omission {
    fn action(&self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::MissingOperation => {
                Some("Revisit the operation inventory and its public entry points.")
            }
            Self::Dependency => {
                Some("Check the dependency map against callers and shared fixtures.")
            }
            Self::UnsupportedExclusion => {
                Some("Revisit the exclusion and require evidence before narrowing scope.")
            }
            Self::Budget => {
                Some("Check the estimate, required work and cleanup reserve against the budget.")
            }
            Self::Unknown => Some(
                "Trace the focused selection to its operations, dependencies, exclusions and budget.",
            ),
        }
    }
}

/// Reject missing, duplicate or redirected item numbers before using a reply.
pub fn validated(
    reply: Value,
    expected: &BTreeMap<usize, bool>,
) -> Result<BTreeMap<usize, Interpretation>> {
    let mut answers = BTreeMap::new();
    for entry in serde_json::from_value::<Reply>(reply)?.items {
        ensure!(
            expected.get(&entry.item) == Some(&entry.omission.action().is_some()),
            "Wrong item or selection attribution"
        );
        ensure!(
            !entry.interpretation.trim().is_empty() && entry.interpretation.len() <= 1024,
            "Invalid interpretation length"
        );
        ensure!(
            answers.insert(entry.item, entry).is_none(),
            "Repeated maintenance item"
        );
    }
    ensure!(answers.len() == expected.len(), "Missing maintenance item");
    Ok(answers)
}

impl Issue<'_> {
    pub fn case<'a>(&self, design: &'a Design) -> Option<&'a Case> {
        design.cases.get(&self.row.case_id).filter(|c| {
            c.revision == self.row.revision
                && c.variants.iter().any(|v| v.id == self.row.variant_id)
        })
    }

    pub fn work(&self, item: usize, design: &Design, case: &Case) -> Value {
        let decisions: Vec<_> = case
            .obligation_ids
            .iter()
            .filter_map(|id| design.obligations.get(id))
            .map(|o| {
                json!({
                    "operation":o.operation_id,
                    "decision":o.decision,
                    "selection_reason":redact(&o.selection_reason)
                })
            })
            .collect();
        let checks: Vec<_> = case
            .checks()
            .map(|c| json!({"id":c.id,"required":c.required,"observe":redact(&c.observed)}))
            .collect();
        json!({"item":item,"record":self.row,"omitted_from_focus":self.omitted(),
            "focused_record":self.focus.and_then(|focus|focus.selected),
            "design":{"guarantee":redact(&case.guarantee),"scope":decisions,"method":case.method,
                      "boundary":redact(&case.boundary),"checks":checks,
                      "questions":case.open_questions.iter().map(|q|redact(q)).collect::<Vec<_>>()}})
    }

    pub fn reference(&self) -> String {
        let mut text = format!(
            "Run {} · {} r{} / {} on {}",
            self.run.id, self.row.case_id, self.row.revision, self.row.variant_id, self.row.target
        );
        if let Some(failure) = self.row.first_failure() {
            text.push_str(&format!(" · first failure at attempt {}", failure.attempt));
        }
        if let Some(focus) = self.focus {
            if let Some(row) = focus.selected {
                text.push_str(&format!(
                    " · focused run {} recorded {:?}",
                    focus.run.id, row.outcome
                ));
            } else {
                text.push_str(&format!(" · omitted by focused run {}", focus.run.id));
            }
        }
        text
    }

    /// Return the detailed interpretation separately from the Git payload.
    pub fn record(
        &self,
        design: &Design,
        answer: Option<&Interpretation>,
        review: &mut Review,
    ) -> String {
        let Some(case) = self.case(design) else {
            if self.row.case_id.starts_with("journey.") {
                return format!(
                    "{}. Load the exact procedure revision and its pinned source steps.",
                    self.reference()
                );
            }
            return format!(
                "{}. Load the exact case revision and variant to interpret this record.",
                self.reference()
            );
        };
        let (category, action) = answer
            .map(|a| a.category.review())
            .unwrap_or_else(|| Category::InsufficientEvidence.review());
        let omission = answer.and_then(|a| a.omission.action()).or_else(|| {
            if self.omitted() {
                Omission::Unknown.action()
            } else {
                None
            }
        });
        let mut proposal = design.propose(
            case,
            omission.unwrap_or(action),
            if omission.is_some() {
                "Check the rule for selecting this variant in a focused campaign."
            } else {
                "Confirm this observation at the stated boundary before changing the design."
            },
        );
        if case.id.starts_with("journey.") {
            proposal.scope = "Review the numbered procedure steps and shared state. Keep the source cases independent.".into();
        }
        proposal.variant_id = self.row.variant_id.clone();
        proposal.check_ids = self
            .row
            .attempts
            .iter()
            .flat_map(|a| &a.checks)
            .filter(|c| {
                c.outcome != Outcome::Passed && case.checks().any(|check| check.id == c.check_id)
            })
            .map(|c| c.check_id.clone())
            .collect();
        review.proposals.insert(proposal);
        let detail = answer
            .map(|a| redact(a.interpretation.trim()))
            .unwrap_or_else(|| action.to_string());
        format!(
            "{}. Interpretation. {category}. {detail} {}",
            self.reference(),
            omission.unwrap_or("")
        )
        .trim_end()
        .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::Evidence;

    #[test]
    fn answers_cannot_invent_items_or_misses() {
        let expected = BTreeMap::from([(1, false)]);
        let valid = json!({"item":1,"category":"test_defect","omission":"none","interpretation":"Verify setup."});
        assert!(validated(json!({"items":[valid]}), &expected).is_ok());
        for invalid in [
            json!([]),
            json!([valid, valid]),
            json!([{"item":2,"category":"test_defect","omission":"none","interpretation":"Verify setup."}]),
            json!([{"item":1,"category":"test_defect","omission":"budget","interpretation":"Verify setup."}]),
        ] {
            assert!(validated(json!({"items":invalid}), &expected).is_err());
        }
    }

    #[test]
    fn diagnostics_and_unbound_observations_never_enter_git() {
        let evidence: Evidence = serde_json::from_value(json!({"current":{"id":"test-run","source_revision":"s","test_revision":"t",
            "selection":{"purpose":"pr"},"result":{"results":[{"case_id":"create","revision":1,"variant_id":"default","target":"local","build":"b",
            "outcome":"failed","attempts":[{"attempt":1,"native_attempt":1,"outcome":"failed",
            "checks":[{"check_id":"unknown","outcome":"failed"},{"check_id":"saved","outcome":"failed"}]}]}]}}})).unwrap();
        let case: Case = serde_json::from_value(json!({"schema_version":1,"id":"create","revision":1,"suite_id":"editing","title":"Create",
            "variants":[{"id":"default"}],"steps":[{"id":"verify","action":"Read","checks":[{"id":"saved"}]}]})).unwrap();
        let mut design = Design::default();
        design.cases.insert(case.id.clone(), case);
        let mut review = Review::default();
        let answer = Interpretation {
            item: 1,
            category: Category::TestDefect,
            omission: Omission::None,
            interpretation: "private interpretation".into(),
        };
        let issue = &evidence.issues()[0];
        let note = issue.record(&design, Some(&answer), &mut review);
        assert!(note.contains("test-run") && note.contains("private interpretation"));
        let record = serde_json::to_string(&review).unwrap();
        assert!(record.contains("saved"));
        for forbidden in [
            "test-run",
            "private interpretation",
            "unknown",
            "failed",
            "attempts",
        ] {
            assert!(!record.contains(forbidden));
        }
        design.cases.get_mut("create").unwrap().revision = 2;
        let mut review = Review::default();
        assert!(
            issue
                .record(&design, None, &mut review)
                .contains("exact case")
        );
        assert!(review.proposals.is_empty());
    }
}
