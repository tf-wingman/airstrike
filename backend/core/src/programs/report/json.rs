//! Export recorded decisions and references without serializing the source
//! definition, raw worker streams or parsed response bodies.

use super::extensions::{Extension, extensions};
use super::metrics::{Metric, metrics};
use airstrike_model::*;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
struct Report<'a> {
    schema: &'static str,
    run: RunSummary,
    metrics: [Metric; 5],
    extensions: Vec<Extension<'a>>,
    definition_revision: i32,
    compiler: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    configuration_range: Option<&'a ConfigurationRange>,
    warnings: &'a [String],
    truncated: bool,
    assignments: &'a [Assignment],
    obligations: &'a [Obligation],
    assessment: &'a Assessment,
    jobs: Vec<JobRecord<'a>>,
}

#[derive(Serialize)]
struct JobRecord<'a> {
    id: Uuid,
    assignment_key: &'a str,
    host: &'a str,
    build_host: &'a str,
    status: State,
    reason: &'a str,
    held: bool,
    quarantined: bool,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
    trials: Vec<TrialRecord<'a>>,
}

#[derive(Serialize)]
struct TrialRecord<'a> {
    id: Uuid,
    ordinal: u32,
    attempts: Vec<AttemptRecord<'a>>,
}

#[derive(Serialize)]
struct AttemptRecord<'a> {
    id: Uuid,
    ordinal: u32,
    status: State,
    reason: &'a str,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    observations: Vec<Receipt<'a>>,
}

#[derive(Serialize)]
struct Receipt<'a> {
    step: &'a str,
    state: ObservationState,
    exit_code: Option<i32>,
    http_status: Option<u16>,
    message: &'a str,
    duration_ms: u64,
    observed_at: DateTime<Utc>,
    grades: &'a [Grade],
    files: &'a [Artifact],
}

fn receipt(obs: &Observation) -> Receipt<'_> {
    Receipt {
        step: &obs.step,
        state: obs.state,
        exit_code: obs.exit_code,
        http_status: obs.http_status,
        message: &obs.message,
        duration_ms: obs.duration_ms,
        observed_at: obs.observed_at,
        grades: &obs.grades,
        files: &obs.files,
    }
}

fn attempt(a: &Attempt) -> AttemptRecord<'_> {
    AttemptRecord {
        id: a.id,
        ordinal: a.ordinal,
        status: a.status,
        reason: &a.reason,
        started_at: a.started_at,
        finished_at: a.finished_at,
        observations: a.observations.iter().map(receipt).collect(),
    }
}

fn job(j: &Job) -> JobRecord<'_> {
    JobRecord {
        id: j.id,
        assignment_key: &j.assignment_key,
        host: &j.host,
        build_host: &j.build_host,
        status: j.status,
        reason: &j.reason,
        held: j.held,
        quarantined: j.quarantined,
        started_at: j.started_at,
        finished_at: j.finished_at,
        trials: j
            .trials
            .iter()
            .map(|t| TrialRecord {
                id: t.id,
                ordinal: t.ordinal,
                attempts: t.attempts.iter().map(attempt).collect(),
            })
            .collect(),
    }
}

pub(super) fn render(run: &Run) -> Result<String, String> {
    let report = Report {
        schema: "airstrike.report.v1",
        run: run.into(),
        metrics: metrics(run),
        extensions: extensions(&run.plan),
        definition_revision: run.plan.revision,
        compiler: &run.plan.compiler,
        configuration_range: run.plan.configuration_range.as_ref(),
        warnings: &run.plan.warnings,
        truncated: run.plan.truncated,
        assignments: &run.plan.assignments,
        obligations: &run.plan.obligations,
        assessment: &run.assessment,
        jobs: run.jobs.iter().map(job).collect(),
    };
    serde_json::to_string(&report).map_err(|_| "Could not encode the run report".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn preserve_assessment_and_artifact_references_without_exporting_raw_data() {
        let mut run = Run::default();
        run.plan.definition.agents.push(Agent {
            instructions: "PRIVATE".into(),
            ..Default::default()
        });
        run.assessment.verdict = Verdict::Fail;
        let id = Uuid::now_v7();
        let obs = Observation {
            stdout: "PRIVATE".into(),
            stderr: "PRIVATE".into(),
            data: json!("PRIVATE"),
            files: vec![Artifact {
                id,
                ..Default::default()
            }],
            ..Default::default()
        };
        let attempt = Attempt {
            observations: vec![obs],
            ..Default::default()
        };
        let trial = Trial {
            attempts: vec![attempt],
            ..Default::default()
        };
        run.jobs.push(Job {
            trials: vec![trial],
            ..Default::default()
        });
        let body = render(&run).unwrap();
        assert!(!body.contains("PRIVATE"));
        let value: Value = serde_json::from_str(&body).unwrap();
        assert!(value.get("configuration_range").is_none());
        assert_eq!(value["assessment"], json!(run.assessment));
        let path = "/jobs/0/trials/0/attempts/0/observations/0/files/0/id";
        assert_eq!(value.pointer(path), Some(&json!(id)));
    }
}
