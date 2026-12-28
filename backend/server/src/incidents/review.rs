//! Group exact symptoms without counting every affected job as an independent
//! outage. Similarity is a lead for the reviewer, never proof of causality.

use super::diagnostics::excerpt;
use airstrike_model::{Incident, IncidentCommand, RunSummary};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn occurrences(
    current: &Incident,
    incidents: &[Incident],
    runs: &[RunSummary],
) -> Value {
    let mut affected_runs = BTreeSet::new();
    let mut sample = vec![];
    let mut records = 0;
    for incident in incidents.iter().filter(|i| {
        i.target_id == current.target_id && i.title == current.title && i.detail == current.detail
    }) {
        records += 1;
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
        "same_plan": frequency,
        "one_example_per_run": sample,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::State;
    use uuid::Uuid;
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
        assert_eq!(result["same_plan"]["terminal_runs"], 2);
        assert_eq!(result["same_plan"]["affected_runs"], 1);
        assert!(!result.to_string().contains("private"));
        incident.run_id = Uuid::now_v7();
        assert!(occurrences(&incident, &events, &runs)["same_plan"].is_null());
    }
}
