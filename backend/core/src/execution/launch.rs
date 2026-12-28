use crate::planner;
use airstrike_model::{Assignment, Job, Plan, Run, Trial};
use chrono::Utc;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// Materialize the complete trial roster before scheduling any work.
pub fn create(plan: Plan, actor: &str) -> Result<Run, String> {
    if plan.truncated || plan.assignments.is_empty() {
        return Err("Launch requires a complete preview containing at least one assignment".into());
    }
    if plan.compiler != planner::compiler() {
        return Err("Program versions changed. Generate a fresh preview".into());
    }
    if plan.digest != planner::plan_digest(&plan) {
        return Err("The frozen plan no longer matches its digest".into());
    }
    planner::check_limits(&plan)?;
    if plan.assignments.iter().any(|a| a.min_pass > a.trials) {
        return Err("Invalid trial threshold".into());
    }

    let jobs = ordered(&plan.assignments)?
        .into_iter()
        .map(|assignment| Job {
            id: Uuid::now_v7(),
            assignment_key: assignment.key.clone(),
            trials: (1..=assignment.trials)
                .map(|ordinal| Trial {
                    id: Uuid::now_v7(),
                    ordinal,
                    attempts: Vec::new(),
                })
                .collect(),
            ..Default::default()
        })
        .collect();
    let mut run = Run {
        id: Uuid::now_v7(),
        target_id: plan.target_id,
        revision: 1,
        actor: actor.to_owned(),
        plan,
        jobs,
        created_at: Utc::now(),
        ..Default::default()
    };
    super::lifecycle::settle(&mut run);
    Ok(run)
}

// Stable admission order also ensures failed prerequisites propagate in one scan.
fn ordered(assignments: &[Assignment]) -> Result<Vec<&Assignment>, String> {
    let mut indices = HashMap::new();
    let mut dependents = vec![Vec::new(); assignments.len()];
    let mut remaining = Vec::with_capacity(assignments.len());
    let mut ready = BTreeSet::new();
    for (index, assignment) in assignments.iter().enumerate() {
        if assignment.key.is_empty() || indices.insert(&assignment.key, index).is_some() {
            return Err("Invalid or duplicate assignment key".into());
        }
        remaining.push(assignment.requires.len());
        if assignment.requires.is_empty() {
            ready.insert((&assignment.key, index));
        }
    }
    for (index, assignment) in assignments.iter().enumerate() {
        for required in &assignment.requires {
            let parent = indices
                .get(required)
                .ok_or("Unknown prerequisite assignment")?;
            dependents[*parent].push(index);
        }
    }
    let mut ordered = Vec::with_capacity(assignments.len());
    while let Some((_, index)) = ready.pop_first() {
        ordered.push(&assignments[index]);
        for &child in &dependents[index] {
            remaining[child] -= 1;
            if remaining[child] == 0 {
                ready.insert((&assignments[child].key, child));
            }
        }
    }
    if ordered.len() != assignments.len() {
        return Err("Assignment dependencies form a cycle".into());
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Step, TestCase};

    fn one_case() -> Plan {
        let mut plan = Plan {
            compiler: planner::compiler(),
            ..Default::default()
        };
        plan.definition.cases.push(TestCase {
            steps: vec![Step::default()],
            ..Default::default()
        });
        plan
    }

    #[test]
    fn frozen_roster_has_fresh_identities_and_no_attempts() {
        let mut plan = one_case();
        plan.assignments = vec![
            Assignment {
                key: "a".into(),
                requires: vec!["b".into()],
                trials: 2,
                ..Default::default()
            },
            Assignment {
                key: "b".into(),
                trials: 1,
                ..Default::default()
            },
        ];
        plan.digest = planner::plan_digest(&plan);
        let run = create(plan.clone(), "author").unwrap();
        assert_eq!(run.jobs[0].assignment_key, "b");
        assert_eq!(run.jobs[0].trials.len(), 1);
        assert_eq!(run.jobs[1].trials.len(), 2);
        assert_eq!(run.jobs[1].trials[1].ordinal, 2);
        assert!(
            run.jobs
                .iter()
                .flat_map(|j| &j.trials)
                .all(|t| t.attempts.is_empty())
        );
        let second = create(plan, "author").unwrap();
        assert_ne!(run.jobs[1].trials[1].id, second.jobs[1].trials[1].id);
    }

    #[test]
    fn rejects_incomplete_corrupt_or_impossible_rosters() {
        let reject = |mut plan: Plan| {
            plan.digest = planner::plan_digest(&plan);
            assert!(create(plan, "author").is_err());
        };
        let mut plan = one_case();
        reject(plan.clone());
        plan.assignments.push(Assignment {
            key: "a".into(),
            trials: 1,
            ..Default::default()
        });
        assert!(create(plan.clone(), "author").is_err());
        let mut obsolete = plan.clone();
        obsolete.compiler.clear();
        reject(obsolete);
        plan.truncated = true;
        reject(plan.clone());
        plan.truncated = false;
        plan.assignments[0].trials = u32::MAX;
        reject(plan.clone());
        plan.assignments[0].trials = 1;
        plan.assignments[0].requires = vec!["missing".into()];
        reject(plan.clone());
        plan.assignments[0].requires = vec!["a".into()];
        reject(plan);
    }
}
