//! Group exact symptoms without counting every affected job as an independent
//! outage. Similarity is a lead for the reviewer, never proof of causality.

use super::{diagnostics::excerpt, resources::affected};
use airstrike_model::{Incident, IncidentCommand, IncidentStatus, Run, RunSummary, State};
use airstrike_storage::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Count each blocked descendant and planned obligation once even in a
/// diamond. Other failed dependencies may have contributed to the blockage.
fn impact(current: &Incident, run: &Run) -> Result<(usize, usize)> {
    let Some(job) = affected(current, run)? else {
        return Ok((0, 0));
    };
    let blocked: BTreeSet<_> = run
        .jobs
        .iter()
        .filter(|j| j.status == State::Blocked)
        .map(|j| &j.assignment_key)
        .collect();
    let mut children = BTreeMap::new();
    for a in run
        .plan
        .assignments
        .iter()
        .filter(|a| blocked.contains(&a.key))
    {
        for parent in &a.requires {
            children.entry(parent).or_insert_with(Vec::new).push(&a.key);
        }
    }
    let mut stack = vec![&job.assignment_key];
    let mut assignments = BTreeSet::new();
    while let Some(key) = stack.pop() {
        if assignments.insert(key)
            && let Some(next) = children.get(key)
        {
            stack.extend(next);
        }
    }
    let obligations: BTreeSet<_> = run
        .plan
        .assignments
        .iter()
        .filter(|a| assignments.contains(&a.key))
        .flat_map(|a| a.checks.iter().map(|check| &check.obligation))
        .collect();
    Ok((assignments.len() - 1, obligations.len()))
}

pub(super) fn evidence(
    current: &Incident,
    run: &Run,
    incidents: &[Incident],
    runs: &[RunSummary],
) -> Result<(String, Value)> {
    let mut data = occurrences(current, incidents, runs);
    let (blocked, obligations) = impact(current, run)?;
    data["blocked_dependents"] = blocked.into();
    data["planned_obligations_in_scope"] = obligations.into();
    let mut summary = format!(
        "Matching symptoms in {} distinct runs. {} runs have unresolved incidents.",
        data["distinct_runs"], data["unresolved_runs"]
    );
    if let Some(total) = data["same_plan"]["terminal_runs"]
        .as_u64()
        .filter(|n| *n > 0)
    {
        summary.push_str(&format!(
            " {} of {total} terminal runs on this plan were affected.",
            data["same_plan"]["affected_runs"]
        ));
    }
    if current.job_id.is_some() {
        summary.push_str(&format!(" This job has {blocked} blocked dependents. Together they cover {obligations} distinct planned obligations."));
    }
    Ok((summary, data))
}

pub(super) fn occurrences(
    current: &Incident,
    incidents: &[Incident],
    runs: &[RunSummary],
) -> Value {
    let mut affected_runs = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let mut sample = vec![];
    let mut records = 0;
    for incident in incidents.iter().filter(|i| {
        i.target_id == current.target_id && i.title == current.title && i.detail == current.detail
    }) {
        records += 1;
        if !matches!(
            incident.status,
            IncidentStatus::Resolved | IncidentStatus::Dismissed
        ) {
            unresolved.insert(incident.run_id);
        }
        if !affected_runs.insert(incident.run_id) || sample.len() == 8 {
            continue;
        }
        let resolution = incident
            .actions
            .iter()
            .find(|entry| entry.command == IncidentCommand::Resolve);
        let duration_ms = resolution.map(|entry| {
            (entry.created_at - incident.created_at)
                .num_milliseconds()
                .max(0)
        });
        sample.push(json!({
            "incident": incident.id, "run": incident.run_id, "opened": incident.created_at,
            "status": incident.status, "time_to_verified_resolution_ms": duration_ms,
            "resolution": excerpt(&incident.resolution, 512),
        }));
    }
    let anchor = runs
        .iter()
        .find(|run| run.target_id == current.target_id && run.id == current.run_id);
    let frequency = anchor.map(|anchor| {
        let mut opportunities = 0;
        let mut affected = 0;
        for run in runs.iter().filter(|run| {
            run.target_id == current.target_id
                && run.status.terminal()
                && run.digest == anchor.digest
        }) {
            opportunities += 1;
            affected += usize::from(affected_runs.contains(&run.id));
        }
        json!({"terminal_runs": opportunities, "affected_runs": affected})
    });
    json!({
        "matching_records": records, "distinct_runs": affected_runs.len(),
        "unresolved_runs": unresolved.len(),
        "same_plan": frequency,
        "one_example_per_run": sample,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, Job, PlannedCheck};
    use uuid::Uuid;

    #[test]
    fn impact_counts_distinct_obligations_across_blocked_dependencies() {
        let mut run = Run::default();
        for (key, requires, obligation, status) in [
            ("root", vec![], "start", State::Error),
            ("left", vec!["root"], "ready", State::Blocked),
            ("right", vec!["root"], "ready", State::Blocked),
            ("join", vec!["left", "right"], "check", State::Blocked),
            ("unrelated", vec![], "other", State::Blocked),
            ("done", vec!["root"], "done", State::Finished),
        ] {
            run.jobs.push(Job {
                id: Uuid::now_v7(),
                assignment_key: key.into(),
                status,
                ..Default::default()
            });
            run.plan.assignments.push(Assignment {
                key: key.into(),
                requires: requires.into_iter().map(String::from).collect(),
                checks: vec![PlannedCheck {
                    obligation: obligation.into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let issue = Incident {
            job_id: Some(run.jobs[0].id),
            ..Default::default()
        };
        assert_eq!(impact(&issue, &run).unwrap(), (3, 3));
    }

    #[test]
    fn same_outage_many_jobs_count_once_and_unrelated_targets_are_excluded() {
        let mut incident = Incident {
            title: "Worker unavailable".into(),
            ..Default::default()
        };
        let mut events = vec![incident.clone(); 8];
        events[0].run_id = Uuid::now_v7();
        events[1].target_id = Uuid::now_v7();
        events[1].resolution = "private".into();
        events[2].detail = "different symptom".into();
        events[2].resolution = "private".into();
        let mut runs = vec![
            RunSummary {
                status: State::Finished,
                ..Default::default()
            };
            4
        ];
        runs[1].id = events[0].run_id;
        runs[1].digest = "other".into();
        runs[2].id = Uuid::now_v7();
        runs[3].id = Uuid::now_v7();
        runs[3].status = State::Running;
        let result = occurrences(&incident, &events, &runs);
        assert_eq!(result["matching_records"], 6);
        assert_eq!(result["distinct_runs"], 2);
        assert_eq!(result["unresolved_runs"], 2);
        assert_eq!(result["same_plan"]["terminal_runs"], 2);
        assert_eq!(result["same_plan"]["affected_runs"], 1);
        assert!(!result.to_string().contains("private"));
        incident.run_id = Uuid::now_v7();
        assert!(occurrences(&incident, &events, &runs)["same_plan"].is_null());
    }
}
