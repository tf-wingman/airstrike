use super::document::{Encoder, Field, table, text};
use airstrike_model::{Disposition, Labels, Run};
use std::collections::BTreeMap;

pub(super) fn configuration(labels: &Labels) -> Field {
    if labels.is_empty() {
        return text("Default");
    }
    text(
        labels
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

pub(super) fn write(out: &mut impl Encoder, run: &Run) {
    let plan = &run.plan;
    let cells: BTreeMap<_, _> = run
        .assessment
        .cells
        .iter()
        .map(|c| (&c.obligation, c))
        .collect();
    let rules: BTreeMap<_, _> = plan
        .definition
        .behaviors
        .iter()
        .map(|b| (&b.key, b))
        .collect();
    let (selected, omitted): (Vec<_>, Vec<_>) = plan
        .obligations
        .iter()
        .partition(|o| o.disposition == Disposition::Selected);

    table(
        out,
        "Obligations",
        [
            "Action",
            "Behavior",
            "Configuration",
            "Rule",
            "Verdict",
            "Reason",
        ],
        selected.into_iter().map(|o| {
            let cell = cells.get(&o.key);
            let rule = rules
                .get(&o.behavior)
                .map(|b| format!("{} · {}", b.expectation, b.origin));
            let reason = match cell {
                Some(c) if c.active => format!("Still running. {}", c.reason),
                Some(c) => c.reason.clone(),
                None => "No recorded decision".into(),
            };
            [
                text(&o.action),
                text(&o.behavior),
                configuration(&o.config),
                text(rule.as_deref().unwrap_or("Unknown")),
                cell.map_or_else(|| text("Unavailable"), |c| Field::Decision(c.verdict)),
                text(reason),
            ]
        }),
    );

    let cases: BTreeMap<_, _> = plan.assignments.iter().map(|a| (&a.key, &a.case)).collect();
    table(
        out,
        "Checks",
        [
            "Case / step",
            "Behavior",
            "Verdict",
            "Expected",
            "Observed",
            "Reason",
            "Attempt",
        ],
        run.assessment.checks.iter().map(|c| {
            let case = cases
                .get(&c.assignment_key)
                .copied()
                .unwrap_or(&c.assignment_key);
            let note = if c.provisional { "Provisional. " } else { "" };
            [
                text(format!("{case} / {}", c.step)),
                text(&c.behavior),
                Field::Decision(c.verdict),
                text(&c.expected),
                text(&c.actual),
                text(format!("{note}{}", c.reason)),
                c.attempt_id
                    .map_or_else(|| text("No attempt"), Field::AttemptRef),
            ]
        }),
    );

    table(
        out,
        "Gaps and omissions",
        [
            "Action",
            "Behavior",
            "Configuration",
            "Disposition",
            "Reason",
        ],
        omitted.into_iter().map(|o| {
            [
                text(&o.action),
                text(&o.behavior),
                configuration(&o.config),
                text(o.disposition.to_string().replace('_', " ")),
                text(&o.reason),
            ]
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::render;
    use airstrike_model::{Cell, CheckResult, Obligation, Verdict};

    #[test]
    fn show_omissions_separately_and_keep_failures_with_ongoing_work() {
        let mut run = Run::default();
        run.plan.obligations.push(Obligation {
            key: "selected".into(),
            ..Default::default()
        });
        run.plan.obligations.push(Obligation {
            disposition: Disposition::Missing,
            reason: "No fixture".into(),
            ..Default::default()
        });
        run.assessment.cells.push(Cell {
            obligation: "selected".into(),
            active: true,
            verdict: Verdict::Fail,
            ..Default::default()
        });
        run.assessment.checks.push(CheckResult {
            verdict: Verdict::Fail,
            provisional: true,
            expected: "refuse".into(),
            actual: "accepted".into(),
            ..Default::default()
        });
        let report = render(&run, "text").unwrap();
        assert!(report.contains("FAIL  |  Still running"));
        assert!(report.contains("FAIL  |  refuse  |  accepted  |  Provisional"));
        assert!(report.contains("missing  |  No fixture"));
    }
}
