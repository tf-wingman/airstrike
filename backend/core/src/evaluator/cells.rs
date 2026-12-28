use super::{decide, outcome};
use airstrike_model::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn unavailable(obligation: &Obligation, reason: &str) -> Cell {
    Cell {
        obligation: obligation.key.clone(),
        verdict: Verdict::Error,
        reason: outcome::excerpt(reason),
        counts: Counts {
            error: 1,
            ..Default::default()
        },
        active: false,
    }
}

/// Compute each selected obligation once. Every required check must pass
/// *in the same trial* before that trial can count toward the threshold.
pub fn cells(plan: &Plan, checks: &[CheckResult]) -> Vec<Cell> {
    let critical: BTreeSet<_> = plan
        .definition
        .behaviors
        .iter()
        .filter(|b| b.critical)
        .map(|b| b.key.as_str())
        .collect();
    let mut routes = BTreeMap::new();
    for assignment in &plan.assignments {
        for check in &assignment.checks {
            routes.insert(check.key.as_str(), (assignment, check));
        }
    }
    let mut by_key = BTreeMap::<_, Vec<_>>::new();
    for check in checks {
        by_key.entry(check.key.as_str()).or_default().push(check);
    }
    let mut cells = Vec::new();
    for obligation in plan
        .obligations
        .iter()
        .filter(|o| o.disposition == Disposition::Selected)
    {
        let mut grouped = BTreeMap::<_, Vec<_>>::new();
        let mut records = Vec::new();
        let mut invalid = obligation.checks.is_empty();
        for key in &obligation.checks {
            let Some((assignment, route)) = routes.get(key.as_str()) else {
                invalid = true;
                continue;
            };
            let Some(mut results) = by_key.remove(key.as_str()) else {
                invalid = true;
                continue;
            };
            results.sort_unstable_by_key(|r| r.trial_id);
            if route.obligation != obligation.key
                || route.behavior != obligation.behavior
                || results.len() != assignment.trials as usize
                || results
                    .windows(2)
                    .any(|pair| !pair[0].trial_id.is_nil() && pair[0].trial_id == pair[1].trial_id)
                || results.iter().any(|r| {
                    (r.trial_id.is_nil() && r.verdict != Verdict::Error)
                        || r.assignment_key != assignment.key
                        || r.behavior != route.behavior
                        || r.step != route.step
                })
            {
                invalid = true;
                continue;
            }
            let minimum = if critical.contains(obligation.behavior.as_str()) {
                assignment.trials
            } else {
                assignment.min_pass
            };
            let columns: &mut Vec<Vec<&CheckResult>> =
                grouped.entry((&assignment.key, minimum)).or_default();
            if let Some(first) = columns.first()
                && first
                    .iter()
                    .map(|r| (r.trial_id, r.attempt_id))
                    .ne(results.iter().map(|r| (r.trial_id, r.attempt_id)))
            {
                invalid = true;
                continue;
            }
            records.extend(results.iter().copied());
            columns.push(results);
        }
        if invalid {
            cells.push(unavailable(
                obligation,
                "Missing or conflicting planned checks",
            ));
            continue;
        }
        let mut decisions = Vec::new();
        let mut summaries = Vec::new();
        for ((_, minimum), columns) in grouped {
            let total = columns[0].len();
            let trials =
                (0..total).map(|i| decide(columns.iter().map(|checks| checks[i].verdict), 0).0);
            let (verdict, counts) = decide(trials, minimum);
            decisions.push(verdict);
            if total > 1 {
                let needed = if minimum == 0 { total as u32 } else { minimum };
                summaries.push((
                    verdict,
                    format!(
                        "{} confirmed, {} possible of {total} trials, {needed} required",
                        counts.pass,
                        total - counts.fail as usize
                    ),
                ));
            }
        }
        let (verdict, _) = decide(decisions, 0);
        let (_, counts) = decide(records.iter().map(|r| r.verdict), 0);
        let provisional = records.iter().any(|r| r.provisional);
        let mut reason = if provisional {
            "Provisional. ".to_owned()
        } else {
            String::new()
        };
        if let Some((_, summary)) = summaries.iter().find(|(v, _)| *v == verdict) {
            reason.push_str(summary);
            reason.push_str(". ");
        }
        if let Some(check) = records.iter().find(|r| r.verdict == verdict) {
            reason.push_str(&check.reason);
        } else if reason.is_empty() {
            reason.push_str("Some required checks remain undecided");
        }
        cells.push(Cell {
            obligation: obligation.key.clone(),
            verdict,
            reason: outcome::excerpt(reason.trim()),
            active: counts.running > 0,
            counts,
        });
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;
    use uuid::Uuid;

    #[test]
    fn two_checks_must_agree_on_the_same_trial() {
        let mut plan = Plan::default();
        plan.definition.behaviors.push(Behavior::default());
        let keys = ["a".to_owned(), "b".to_owned()];
        plan.obligations.push(Obligation {
            checks: keys.to_vec(),
            ..Default::default()
        });
        plan.assignments.push(Assignment {
            trials: 2,
            min_pass: 1,
            checks: keys
                .map(|key| PlannedCheck {
                    key,
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        });
        let mut checks = [
            ("a", Pass, 1),
            ("b", Fail, 1),
            ("a", Fail, 2),
            ("b", Pass, 2),
        ]
        .map(|(key, verdict, id)| CheckResult {
            key: key.into(),
            verdict,
            trial_id: Uuid::from_u128(id),
            ..Default::default()
        });
        assert_eq!(cells(&plan, &checks)[0].verdict, Fail);
        checks.swap(1, 3);
        assert_eq!(cells(&plan, &checks)[0].verdict, Fail);
        checks.swap(1, 3);
        checks[1].verdict = Pass;
        assert_eq!(cells(&plan, &checks)[0].verdict, Pass);
        plan.definition.behaviors[0].critical = true;
        assert_eq!(cells(&plan, &checks)[0].verdict, Fail);
        checks[3].verdict = Running;
        let failed = &cells(&plan, &checks)[0];
        assert_eq!(failed.verdict, Fail);
        assert!(failed.active);
        assert_eq!(failed.counts.running, 1);
        assert_eq!(cells(&plan, &checks[..3])[0].verdict, Error);
        checks[0].attempt_id = Some(Uuid::now_v7());
        assert_eq!(cells(&plan, &checks)[0].verdict, Error);
    }
}
