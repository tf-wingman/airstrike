use super::document::{Encoder, Field, table, text};
use airstrike_model::{Counts, Disposition, Labels, Run};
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

// One obligation can pass its trial threshold despite failed or missing
// checks. Display the recorded distribution alongside the official outcome.
fn check_counts(counts: &Counts) -> Field {
    let rows = [
        (counts.pass, "passed"),
        (counts.fail, "failed"),
        (counts.error, "errored"),
        (counts.blocked, "blocked"),
        (counts.inconclusive, "inconclusive"),
        (counts.running, "running"),
        (counts.not_run, "not run"),
    ];
    let outcomes: Vec<_> = rows
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect();
    if outcomes.is_empty() {
        text("Unavailable")
    } else {
        text(outcomes.join(" · "))
    }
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
            "Operation",
            "Expected behavior",
            "Configuration",
            "Rule",
            "Verdict",
            "Reason",
            "Assertion outcomes",
        ],
        selected.into_iter().map(|o| {
            let cell = cells.get(&o.key);
            let rule = rules.get(&o.behavior).map(|b| {
                let hard = if b.critical { " · critical" } else { "" };
                format!("{} · {}{hard}", b.expectation, b.origin)
            });
            let reason = match cell {
                Some(c) if c.active => format!("Still running. {}", c.display_reason()),
                Some(c) => c.display_reason().to_owned(),
                None => "No recorded decision".into(),
            };
            [
                text(&o.action),
                text(&o.behavior),
                configuration(&o.config),
                text(rule.as_deref().unwrap_or("Unknown")),
                cell.map_or_else(|| text("Unavailable"), |c| Field::Decision(c.verdict)),
                text(reason),
                cell.map_or_else(|| text("Unavailable"), |c| check_counts(&c.counts)),
            ]
        }),
    );

    let cases: BTreeMap<_, _> = plan.assignments.iter().map(|a| (&a.key, &a.case)).collect();
    // A trial exists before its first attempt. Keep blocked and unstarted
    // checks traceable to a specific configuration of a repeated case.
    let trials: BTreeMap<_, _> = run
        .jobs
        .iter()
        .enumerate()
        .flat_map(|(i, job)| {
            job.trials
                .iter()
                .map(move |trial| ((&job.assignment_key, trial.id), (i + 1, trial.ordinal)))
        })
        .collect();
    table(
        out,
        "Assertions",
        [
            "Case / step",
            "Job and trial",
            "Expected behavior",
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
                trials.get(&(&c.assignment_key, c.trial_id)).map_or_else(
                    || text("Unknown"),
                    |&(number, trial)| Field::JobRef { number, trial },
                ),
                text(&c.behavior),
                Field::Decision(c.verdict),
                text(&c.expected),
                text(&c.actual),
                text(format!("{note}{}", c.display_reason())),
                c.attempt_id
                    .map_or_else(|| text("No attempt"), Field::AttemptRef),
            ]
        }),
    );

    table(
        out,
        "Gaps and omissions",
        [
            "Operation",
            "Expected behavior",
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
                text(o.display_reason()),
            ]
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::render;
    use airstrike_model::{Behavior, Cell, CheckResult, Obligation, Verdict};

    #[test]
    fn a_passing_threshold_keeps_the_distribution_of_checks_visible() {
        let mut run = Run::default();
        run.plan.obligations.push(Obligation::default());
        run.assessment.cells.push(Cell {
            verdict: Verdict::Pass,
            counts: Counts {
                pass: 18,
                fail: 1,
                inconclusive: 1,
                ..Default::default()
            },
            ..Default::default()
        });
        for format in ["text", "html"] {
            let body = render(&run, format).unwrap();
            assert!(body.contains("Assertion outcomes"));
            assert!(body.contains("18 passed · 1 failed · 1 inconclusive"));
        }
    }

    #[test]
    fn render_qa_labels_without_rewriting_the_exported_evidence() {
        let mut run = Run::default();
        run.plan.scope.behaviors.push("check-action".into());
        run.plan.obligations.push(Obligation {
            action: "action".into(),
            behavior: "check-action".into(),
            disposition: Disposition::Missing,
            reason: "No enabled case implements this behavior".into(),
            ..Default::default()
        });
        run.assessment.checks.push(CheckResult {
            actual: "Original check behavior".into(),
            ..Default::default()
        });
        for format in ["text", "html"] {
            let body = render(&run, format).unwrap();
            assert!(body.contains("Operation"));
            assert!(body.contains("Expected behavior filter"));
            assert!(body.contains("No enabled case implements this expected behavior"));
            assert!(body.contains("check-action"));
            assert!(body.contains("Original check behavior"));
        }
        let json: serde_json::Value = serde_json::from_str(&render(&run, "json").unwrap()).unwrap();
        assert_eq!(json["obligations"][0]["action"], "action");
        assert_eq!(json["obligations"][0]["behavior"], "check-action");
        assert_eq!(
            json["obligations"][0]["reason"],
            run.plan.obligations[0].reason
        );
        assert_eq!(
            json["assessment"]["checks"][0]["actual"],
            "Original check behavior"
        );
    }

    #[test]
    fn show_omissions_separately_and_keep_failures_with_ongoing_work() {
        let mut run = Run::default();
        run.plan.definition.behaviors.push(Behavior {
            critical: true,
            ..Default::default()
        });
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
        assert!(report.contains("critical  |  FAIL  |  Still running"));
        assert!(report.contains("FAIL  |  refuse  |  accepted  |  Provisional"));
        assert!(report.contains("missing  |  No fixture"));
    }
}
