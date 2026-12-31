use super::{AttemptResult, Case, Document, VariantResult, View, text};
use crate::coverage::checked;
use airstrike_methods::{pairwise_coverage, property_coverage};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl View<'_> {
    /// A retry adds an attempt, never another covered pair. Rows on different
    /// targets use the same factor model but separate observed input sets.
    pub(super) fn pairwise(&self, summary: &mut Document, report: &mut Document) {
        let mut groups = BTreeMap::new();
        for row in &self.run.results {
            let Some(case) = self.case(row).filter(|case| case.method == "pairwise") else {
                continue;
            };
            let observed = groups
                .entry((case.id.as_str(), case.revision, &row.target))
                .or_insert_with(BTreeSet::new);
            if row.attempts.iter().any(checked)
                && self
                    .plan
                    .targets
                    .iter()
                    .any(|target| target.id == row.target && target.build == row.build)
            {
                observed.insert(&row.variant_id);
            }
        }
        if groups.is_empty() {
            return;
        }
        let mut rows = Vec::new();
        for ((id, revision, target), observed) in groups {
            let case = self.cases[&(id, revision)];
            let params = json!(case.parameters);
            let planned = Value::Array(case.variants.iter().map(|v| json!(v.inputs)).collect());
            let executed = Value::Array(
                case.variants
                    .iter()
                    .filter(|v| observed.contains(&v.id))
                    .map(|v| json!(v.inputs))
                    .collect(),
            );
            let mut row = vec![
                text(format!("{id} r{revision}")),
                self.field(target),
                self.field(params["selection"].as_str().unwrap_or_default()),
            ];
            match pairwise_coverage(&params, &planned, &executed) {
                Ok(pairs) => {
                    row.extend(["feasible", "planned", "executed"].map(|field| text(&pairs[field])))
                }
                Err(error) => row.extend([
                    text("Unknown"),
                    text("Unknown"),
                    text(format!("Unverified · {error}")),
                ]),
            }
            rows.push(row);
        }
        let headings = [
            "Case revision",
            "Target",
            "Selection",
            "Feasible pairs",
            "Planned pairs",
            "Executed pairs",
        ];
        for doc in [summary, report] {
            doc.heading("Pairwise coverage");
            doc.paragraph("Planned pairs come from the saved variants. Executed pairs require an observed behavior on this target. A failed check still counts as an observation.");
            doc.table(&headings, rows.iter().cloned());
        }
    }

    /// The executor stores zero for both an unobserved count and an observed
    /// zero. A matching generator record distinguishes the two in the report.
    pub(super) fn trial_count(&self, row: &VariantResult, attempt: &AttemptResult) -> Option<u64> {
        let Some(case) = self.case(row).filter(|case| case.method == "property") else {
            return Some(attempt.trials);
        };
        let parameters = json!(case.parameters);
        let mut recorded = attempt.checks.iter().filter_map(|check| {
            property_coverage(&parameters, check.actual.as_ref()?).ok()?["actual"].as_u64()
        });
        let count = recorded.next()?;
        (count == attempt.trials && recorded.all(|n| n == count)).then_some(count)
    }

    pub(super) fn trial_total(&self) -> String {
        let total = self.coverage.counts.trials;
        let unknown = self.run.results.iter().any(|row| {
            row.attempts
                .iter()
                .any(|attempt| self.trial_count(row, attempt).is_none())
        });
        match (unknown, total) {
            (false, _) => total.to_string(),
            (true, 0) => "Unknown".into(),
            (true, _) => format!("{total} confirmed · other counts unknown"),
        }
    }

    pub(super) fn method(&self, doc: &mut Document, case: &Case) {
        if !case.method.is_empty() {
            let mut label = format!("Method · {} v{}", case.method, case.method_version);
            if !case.implementation.is_empty() {
                label.push_str(&format!(
                    " · {} v{}",
                    case.implementation, case.implementation_version
                ));
            }
            doc.paragraph(&label);
        }
        if case.method == "property" {
            doc.table(
                &[
                    "Domain",
                    "Generator",
                    "Property",
                    "Trial budget",
                    "Planned replay",
                ],
                [["domain", "generator", "rule", "trials", "replay"]
                    .iter()
                    .map(|id| {
                        case.parameters
                            .get(*id)
                            .map_or_else(|| text(&self.template.missing), text)
                    })
                    .collect()],
            );
        }
    }
}
