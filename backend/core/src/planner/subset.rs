use super::plan_digest;
use airstrike_model::{Disposition, Plan};
use std::collections::{BTreeMap, BTreeSet};

/// Rerun one assignment with its original prerequisite closure. This never
/// expands a selector against a newer definition or silently schedules peers.
pub fn subset(plan: &Plan, assignment_key: &str) -> Result<Plan, String> {
    if plan.truncated {
        return Err("Cannot rerun an incomplete preview".into());
    }
    let assignments: BTreeMap<_, _> = plan
        .assignments
        .iter()
        .map(|a| (a.key.as_str(), a))
        .collect();
    let root = assignments
        .get(assignment_key)
        .ok_or("Unknown assignment")?;
    let mut keep = BTreeSet::new();
    let mut checks = BTreeSet::new();
    let mut pending = vec![assignment_key];
    while let Some(key) = pending.pop() {
        if keep.insert(key) {
            let job = assignments.get(key).ok_or("Unknown prerequisite")?;
            pending.extend(job.requires.iter().map(String::as_str));
            checks.extend(job.checks.iter().map(|check| check.key.as_str()));
        }
    }

    let mut next = plan.clone();
    if next.scope.slice.take().is_some() {
        next.configuration_range = None;
        next.warnings
            .retain(|w| !w.starts_with("Configuration slice "));
    }
    next.assignments.retain(|a| keep.contains(a.key.as_str()));
    next.scope.cases = vec![root.case.clone()];
    next.scope.when = root
        .config
        .iter()
        .map(|(key, value)| (key.clone(), vec![value.clone()]))
        .collect();
    for obligation in &mut next.obligations {
        obligation
            .checks
            .retain(|key| checks.contains(key.as_str()));
        if obligation.disposition == Disposition::Selected && obligation.checks.is_empty() {
            obligation.disposition = Disposition::Unselected;
            obligation.reason = "Outside the job rerun".into();
        }
    }
    let warning = "Coverage is limited to the rerun job and its original prerequisites".to_string();
    if !next.warnings.contains(&warning) {
        next.warnings.push(warning);
    }
    next.digest = plan_digest(&next);
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, Obligation, PlannedCheck};

    #[test]
    fn scoped_rerun_removes_shared_checks_and_includes_indirect_prerequisites() {
        let job = |name: &str, requires: &[&str]| Assignment {
            key: name.into(),
            case: name.into(),
            requires: requires.iter().map(|key| key.to_string()).collect(),
            checks: vec![PlannedCheck {
                key: name.into(),
                ..PlannedCheck::default()
            }],
            ..Assignment::default()
        };
        let plan = Plan {
            assignments: vec![
                job("read", &["open"]),
                job("open", &["create"]),
                job("create", &[]),
                job("write", &[]),
            ],
            obligations: vec![
                Obligation {
                    disposition: Disposition::Selected,
                    checks: vec!["read".into(), "write".into()],
                    ..Obligation::default()
                },
                Obligation {
                    disposition: Disposition::Selected,
                    checks: vec!["write".into()],
                    ..Obligation::default()
                },
            ],
            ..Plan::default()
        };
        let next = subset(&plan, "read").unwrap();
        assert_eq!(next.assignments, plan.assignments[..3]);
        assert_eq!(next.scope.cases, ["read"]);
        assert_eq!(next.obligations[0].checks, ["read"]);
        assert_eq!(next.obligations[1].disposition, Disposition::Unselected);
        assert_eq!(next.digest, plan_digest(&next));
        assert_eq!(subset(&next, "read").unwrap(), next);
        assert!(subset(&next, "write").is_err());
    }
}
