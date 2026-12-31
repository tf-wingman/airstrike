use super::{AttemptResult, Case, Document, VariantResult, View, text};
use airstrike_methods::property_coverage;
use serde_json::json;

impl View<'_> {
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
            doc.paragraph(&format!(
                "Method · {} v{} · {} v{}",
                case.method, case.method_version, case.implementation, case.implementation_version
            ));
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
