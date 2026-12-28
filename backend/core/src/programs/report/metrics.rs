use airstrike_model::{Run, Verdict};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Serialize)]
pub(super) struct Metric {
    pub name: &'static str,
    pub unit: &'static str,
    pub numerator: u32,
    pub denominator: Option<u32>,
}

impl fmt::Display for Metric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.numerator;
        let Some(d) = self.denominator else {
            return write!(f, "{n}/unknown · unavailable");
        };
        if d == 0 || n > d {
            return write!(f, "{n}/{d} · unavailable");
        }
        write!(f, "{n}/{d} · {:.1}%", 100.0 * f64::from(n) / f64::from(d))
    }
}

pub(super) fn metrics(run: &Run) -> [Metric; 5] {
    let coverage = &run.assessment.coverage;
    let known = !(run.plan.truncated || coverage.truncated);
    let mut trials = BTreeMap::new();
    // Canonical assessment contains one record per check and trial. A
    // recorded abstention is usable evidence, even if it settles no verdict.
    for check in &run.assessment.checks {
        let usable = check.attempt_id.is_some()
            && matches!(
                check.verdict,
                Verdict::Pass | Verdict::Fail | Verdict::Inconclusive
            );
        *trials.entry(check.trial_id).or_insert(true) &= usable;
    }
    let total_trials = run
        .plan
        .assignments
        .iter()
        .try_fold(0u32, |n, a| n.checked_add(a.trials));
    let finished = run.jobs.iter().filter(|job| job.status.terminal()).count();
    [
        Metric {
            name: "Selection",
            unit: "applicable obligations",
            numerator: coverage.selected,
            denominator: known.then_some(coverage.applicable),
        },
        Metric {
            name: "Evaluated",
            unit: "selected obligations",
            numerator: coverage.evaluated,
            denominator: Some(coverage.selected),
        },
        Metric {
            name: "Agreement",
            unit: "evaluated obligations",
            numerator: run.assessment.counts.pass,
            denominator: Some(coverage.evaluated),
        },
        Metric {
            name: "Trial completion",
            unit: "planned trials",
            numerator: trials.values().filter(|&&usable| usable).count() as u32,
            denominator: total_trials,
        },
        Metric {
            name: "Accounted for",
            unit: "planned jobs",
            numerator: finished as u32,
            denominator: Some(run.plan.assignments.len() as u32),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, CheckResult, Job, State};
    use uuid::Uuid;

    #[test]
    fn distinguish_selection_evaluation_and_agreement() {
        let mut run = Run::default();
        assert!(
            metrics(&run)
                .iter()
                .all(|m| m.to_string().contains("unavailable"))
        );
        run.assessment.coverage.applicable = 8;
        run.assessment.coverage.selected = 4;
        run.assessment.coverage.evaluated = 3;
        run.assessment.counts.pass = 3;
        let m = metrics(&run);
        assert_eq!(m[0].to_string(), "4/8 · 50.0%");
        assert_eq!(m[1].to_string(), "3/4 · 75.0%");
        assert_eq!(m[2].to_string(), "3/3 · 100.0%");
        run.plan.truncated = true;
        assert!(metrics(&run)[0].to_string().contains("unknown"));
    }

    #[test]
    fn trial_completion_never_counts_individual_checks_or_attempts() {
        let mut run = Run::default();
        run.plan.assignments.push(Assignment {
            trials: 2,
            ..Default::default()
        });
        run.jobs.push(Job {
            status: State::Blocked,
            ..Default::default()
        });
        let check = CheckResult {
            trial_id: Uuid::now_v7(),
            attempt_id: Some(Uuid::now_v7()),
            verdict: Verdict::Pass,
            ..Default::default()
        };
        run.assessment.checks.push(check.clone());
        run.assessment.checks.push(CheckResult {
            verdict: Verdict::Inconclusive,
            ..check.clone()
        });
        run.assessment.checks.push(CheckResult {
            trial_id: Uuid::now_v7(),
            verdict: Verdict::Error,
            ..check
        });
        assert_eq!(metrics(&run)[3].to_string(), "1/2 · 50.0%");
        assert_eq!(metrics(&run)[4].to_string(), "1/1 · 100.0%");
    }
}
