use super::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

mod display;

choice!(Disposition {
    Selected,
    Unselected,
    Excluded,
    NotApplicable,
    Unspecified,
    Missing,
    Invalid
});
choice!(State {
    Queued,
    Running,
    Stopping,
    Stopped,
    Aborting,
    Aborted,
    Finished,
    Blocked,
    Error
});
choice!(Verdict {
    NotRun,
    Running,
    Pass,
    Fail,
    Error,
    Blocked,
    Inconclusive
});
choice!(CommandKind {
    Start,
    Stop,
    Resume,
    Abort,
    Retry,
    Rerun
});
choice!(ObservationState {
    Completed,
    Blocked,
    Error,
    Aborted,
    Uncertain
});

impl State {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Aborted | Self::Finished | Self::Blocked | Self::Error
        )
    }
}
impl Verdict {
    pub fn evaluated(self) -> bool {
        matches!(self, Self::Pass | Self::Fail)
    }
}

record!(
    /// One-based page of configurations after Campaign, Host and dimension filters.
    ConfigurationSlice { number: u32, rows: u32 }
);
record!(
    /// Inclusive row numbers in the filtered grid, before checking applicability.
    /// The planner bounds slices and rows so these values are exact in JavaScript.
    ConfigurationRange { first: u64, last: u64, total: u64, slices: u32 }
);

record!(LaunchScope {
    campaign: String, host: String, cases: Vec<String>, behaviors: Vec<String>,
    when: Filters, policy: Option<Coverage>, seed: u32,
    // A missing key requests the union of all matrices, as in older plans.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    matrix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    slice: Option<ConfigurationSlice>
});
record!(StartRun {
    scope: LaunchScope,
    digest: String
});
record!(Control { revision: i32, job_id: Option<Uuid>, command: CommandKind });

record!(Plan {
    target_id: Uuid, revision: i32, source: String, source_revision: String,
    digest: String, compiler: String, definition: Definition, scope: LaunchScope,
    assignments: Vec<Assignment>, obligations: Vec<Obligation>, warnings: Vec<String>, truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    configuration_range: Option<ConfigurationRange>
});
record!(Assignment {
    key: String, case: String, config: Labels, hosts: Vec<String>, build_hosts: Vec<String>,
    requires: Vec<String>, checks: Vec<PlannedCheck>, trials: u32, min_pass: u32,
    blocked: String, reasons: Vec<String>
});
record!(PlannedCheck {
    key: String,
    step: String,
    behavior: String,
    obligation: String,
    digest: String
});
record!(Obligation {
    key: String, action: String, behavior: String, config: Labels, disposition: Disposition,
    reason: String, checks: Vec<String>, digest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    expected: Option<String>
});

record!(Run {
    id: Uuid, target_id: Uuid, parent_run_id: Option<Uuid>, revision: i32,
    status: State, actor: String, plan: Plan, jobs: Vec<Job>, assessment: Assessment,
    created_at: DateTime<Utc>, started_at: Option<DateTime<Utc>>, finished_at: Option<DateTime<Utc>>
});
record!(RunSummary {
    id: Uuid, target_id: Uuid, parent_run_id: Option<Uuid>, revision: i32, status: State,
    actor: String, scope: LaunchScope, digest: String, source_revision: String, hosts: Vec<String>, cases: Vec<String>,
    job_count: u32, finished_jobs: u32, counts: Counts, created_at: DateTime<Utc>,
    started_at: Option<DateTime<Utc>>, finished_at: Option<DateTime<Utc>>
});
record!(Job {
    id: Uuid, assignment_key: String, host: String, build_host: String,
    status: State, reason: String, trials: Vec<Trial>, held: bool, quarantined: bool,
    // A permanent cutoff is different from a resumable operator pause.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cutoff: bool,
    started_at: Option<DateTime<Utc>>, finished_at: Option<DateTime<Utc>>
});
record!(Trial { id: Uuid, ordinal: u32, attempts: Vec<Attempt> });
record!(Attempt {
    id: Uuid, ordinal: u32, status: State, reason: String, observations: Vec<Observation>,
    started_at: DateTime<Utc>, finished_at: Option<DateTime<Utc>>
});
record!(Observation {
    step: String, state: ObservationState, exit_code: Option<i32>, stdout: String, stderr: String,
    http_status: Option<u16>, data: Value, message: String, duration_ms: u64,
    observed_at: DateTime<Utc>, grades: Vec<Grade>, files: Vec<Artifact>
});
record!(Artifact {
    id: Uuid,
    name: String,
    media_type: String,
    digest: String,
    bytes: u64
});
record!(Grade {
    behavior: String, agent: String, model: String, effort: String, verdict: Verdict,
    reason: String, citations: Vec<String>, provisional: bool
});

record!(Assessment {
    evaluator: String, digest: String, cells: Vec<Cell>, checks: Vec<CheckResult>,
    counts: Counts, coverage: CoverageStats, verdict: Verdict
});
record!(Cell {
    obligation: String,
    verdict: Verdict,
    reason: String,
    counts: Counts,
    active: bool
});
record!(CheckResult {
    key: String, assignment_key: String, behavior: String, step: String,
    trial_id: Uuid, attempt_id: Option<Uuid>, verdict: Verdict, expected: String,
    actual: String, reason: String, provisional: bool
});
record!(Counts {
    pass: u32,
    fail: u32,
    error: u32,
    blocked: u32,
    inconclusive: u32,
    running: u32,
    not_run: u32
});
record!(CoverageStats {
    applicable: u32,
    selected: u32,
    evaluated: u32,
    gaps: u32,
    excluded: u32,
    unselected: u32,
    not_applicable: u32,
    invalid: u32,
    missing: u32,
    truncated: bool
});
record!(LogEntry {
    sequence: i64, run_id: Uuid, job_id: Option<Uuid>, attempt_id: Option<Uuid>,
    source: String, level: String, message: String, step_key: String, observed_at: DateTime<Utc>
});
record!(LogPage { entries: Vec<LogEntry>, next: i64, more: bool });
record!(Event {
    sequence: i64, kind: String, data: Value, run_id: Option<Uuid>, created_at: DateTime<Utc>
});
record!(EventPage { entries: Vec<Event>, next: i64, more: bool });

impl From<&Run> for RunSummary {
    fn from(run: &Run) -> Self {
        let mut hosts: Vec<_> = run
            .jobs
            .iter()
            .flat_map(|job| [&job.host, &job.build_host])
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        hosts.sort();
        hosts.dedup();
        let mut cases: Vec<_> = run
            .plan
            .assignments
            .iter()
            .map(|a| a.case.clone())
            .collect();
        cases.sort();
        cases.dedup();
        Self {
            id: run.id,
            target_id: run.target_id,
            parent_run_id: run.parent_run_id,
            revision: run.revision,
            status: run.status,
            actor: run.actor.clone(),
            scope: run.plan.scope.clone(),
            digest: run.plan.digest.clone(),
            source_revision: run.plan.source_revision.clone(),
            hosts,
            cases,
            job_count: run.jobs.len() as u32,
            finished_jobs: run.jobs.iter().filter(|job| job.status.terminal()).count() as u32,
            counts: run.assessment.counts.clone(),
            created_at: run.created_at,
            started_at: run.started_at,
            finished_at: run.finished_at,
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn matrix_selector_round_trips_without_changing_legacy_scope_digests() {
        let prior = serde_json::json!({
            "campaign":"all", "host":"", "cases":[], "behaviors":[],
            "when":{}, "policy":null, "seed":0
        });
        let mut scope: LaunchScope = serde_json::from_value(prior.clone()).unwrap();
        assert_eq!(scope.matrix, None);
        assert_eq!(digest(&prior), digest(&scope));
        scope.matrix = Some("editing".into());
        assert_ne!(digest(&prior), digest(&scope));
        let encoded = serde_json::to_value(&scope).unwrap();
        assert_eq!(encoded["matrix"], "editing");
        assert_eq!(
            serde_json::from_value::<LaunchScope>(encoded).unwrap(),
            scope
        );
    }

    #[test]
    fn new_cutoffs_round_trip_without_changing_existing_job_digests() {
        let prior = serde_json::json!({
            "id":Uuid::nil(), "assignment_key":"check", "host":"local","build_host":"",
            "status":"stopping", "reason":"paused", "trials":[], "held":false,
            "quarantined":false, "started_at":null, "finished_at":null
        });
        let mut job: Job = serde_json::from_value(prior.clone()).unwrap();
        assert!(!job.cutoff);
        assert_eq!(digest(&prior), digest(&job));
        job.cutoff = true;
        let encoded = serde_json::to_value(&job).unwrap();
        assert_eq!(encoded["cutoff"], true);
        assert_eq!(serde_json::from_value::<Job>(encoded).unwrap(), job);
    }

    #[test]
    fn summary_counts_finished_not_suspended_and_deduplicates_hosts() {
        let job = |host: &str, status| Job {
            host: host.into(),
            status,
            ..Default::default()
        };
        let run = Run {
            plan: Plan {
                assignments: vec![
                    Assignment {
                        case: "smoke".into(),
                        ..Default::default()
                    };
                    2
                ],
                ..Default::default()
            },
            jobs: vec![
                job("b", State::Finished),
                job("a", State::Stopped),
                job("a", State::Blocked),
                job("", State::Queued),
            ],
            ..Default::default()
        };
        let summary = RunSummary::from(&run);
        assert_eq!(summary.hosts, ["a", "b"]);
        assert_eq!(summary.cases, ["smoke"]);
        assert_eq!(summary.job_count, 4);
        assert_eq!(summary.finished_jobs, 2);
        assert!(!Verdict::Error.evaluated());
    }
}
