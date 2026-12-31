//! Campaign execution. The server supplies the selected revisions, authorized
//! targets and limits. The native runner owns assertions and ordinary fixtures.

mod checkpoint;
pub use checkpoint::{observe, observe_batch, read_checkpoint};
mod checks;
#[cfg(test)]
mod fixture;
mod plan;
mod reconcile;
mod reparse;
pub use reparse::{PARSER_REVISION, reinterpret};
mod scheduler;
mod worker;
pub use scheduler::execute;

use airstrike_cases::Case;
pub use airstrike_runner::{Binding, Outcome, RunProfile, Runner};
pub use airstrike_sandbox::is_screenshot;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};

/// Immutable inputs to one run. Only the server can grant target permissions.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub run_id: String,
    pub test_revision: String,
    pub source_revision: String,
    pub cases: Vec<Case>,
    pub bindings: Vec<Binding>,
    pub profiles: Vec<RunProfile>,
    pub selected: Vec<Selection>,
    pub targets: Vec<Target>,
    pub limits: Limits,
}

/// A selection is explicit. An empty list never implies the whole suite.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub case_id: String,
    pub variant_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub build: String,
    pub runners: Vec<Runner>,
    pub capabilities: Vec<String>,
    pub resources: Vec<String>,
}

impl Target {
    /// Run in the local sandbox with no named resources or extra capabilities.
    pub fn local(build: impl Into<String>) -> Self {
        Self {
            id: "local".into(),
            build: build.into(),
            runners: vec![Runner::Pytest, Runner::Cargo, Runner::Playwright],
            capabilities: vec![],
            resources: vec![],
        }
    }
}

/// Wall time, cumulative runner time and bytes per output file are distinct.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub parallel: usize,
    pub timeout_secs: u64,
    pub runner_secs: u64,
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            parallel: 2,
            timeout_secs: 3600,
            runner_secs: 3600,
            max_bytes: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Run,
    Pause,
    Stop,
    /// The server is closing. Drain active commands and return a nonterminal
    /// checkpoint so a user can recover the remaining work after restart.
    Suspend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    New,
    Recover,
    Retry,
}

/// Progress is transient. The run result and its event sequence are durable.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    pub state: String,
    pub total: usize,
    pub completed: usize,
    pub blocked: usize,
    pub active: Vec<String>,
    pub cleanup: Vec<String>,
    pub event: Event,
}

/// All selected work, including gaps. Only evidence paths and observations
/// belong here. Raw command output stays in the local test workspace.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RunResult {
    pub run_id: String,
    pub source_revision: String,
    pub test_revision: String,
    pub state: String,
    pub results: Vec<VariantResult>,
    pub issues: Vec<String>,
    pub unknown: Vec<String>,
    pub events: Vec<Event>,
    pub discovered: usize,
    pub collected: usize,
    pub elapsed_ms: u64,
    pub runner_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VariantResult {
    pub build: String,
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub target: String,
    pub profile_id: String,
    pub native_id: String,
    pub outcome: Outcome,
    pub reason: String,
    pub attempts: Vec<AttemptResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AttemptResult {
    /// Unique within case, variant and target across native and user retries.
    pub attempt: u32,
    pub native_attempt: u32,
    pub started: bool,
    pub outcome: Outcome,
    pub native_outcome: Option<Outcome>,
    pub reason: String,
    pub cleanup: Option<Outcome>,
    /// Only case checks remain unresolved. A manual observation may settle
    /// them, but it cannot clear a native teardown or worker cleanup issue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pending_cleanup_checks: bool,
    pub checks: Vec<CheckResult>,
    pub evidence: Vec<String>,
    pub trials: u64,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckResult {
    pub manual_by: String,
    pub step_id: String,
    pub check_id: String,
    /// Matching one-based lines in this attempt's events.jsonl, including repeats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_lines: Vec<usize>,
    pub required: bool,
    pub cleanup: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expected: Option<Value>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub actual: Option<Value>,
    pub comparison: String,
    pub outcome: Outcome,
    pub reason: String,
    pub manual: Option<ManualObservation>,
}

// An explicit null is an observed value. Absence means no observation.
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    /// Controller time when the event was recorded. For a native observation
    /// this is parse time. The evidence file supplies its original line order.
    pub time: DateTime<Utc>,
    pub source: String,
    pub sequence: u64,
    pub attempt: u32,
    pub case_id: String,
    pub variant_id: String,
    pub step_id: String,
    pub event: String,
    pub evidence: String,
}

/// The server supplies observer and time from the authenticated session.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ManualObservation {
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub target: String,
    pub attempt: u32,
    pub check_id: String,
    pub observer: String,
    pub time: DateTime<Utc>,
    pub action: String,
    pub actual: Value,
    pub evidence: String,
    pub judgment: Option<bool>,
}

/// Backend-provided pinned snapshots and a Git-ignored run directory. A product
/// profile cannot supply a host route, filesystem path or shell command.
#[derive(Clone, Debug)]
pub struct Workspace {
    pub tests: PathBuf,
    pub source: Option<PathBuf>,
    pub product_dir: Option<PathBuf>,
    pub output: PathBuf,
    pub remote: BTreeMap<String, airstrike_remote::AuthorizedRemote>,
}

impl Workspace {
    pub fn new(tests: PathBuf, source: Option<PathBuf>, output: PathBuf) -> Self {
        Self {
            tests,
            source,
            product_dir: None,
            output,
            remote: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_explicit_null_is_distinct_from_a_missing_observation() {
        let mut record = json!({
            "manual_by":"", "step_id":"read", "check_id":"value", "required":true,
            "cleanup":false, "expected":null, "comparison":"eq",
            "outcome":"unverified", "reason":"absent", "manual":null
        });
        for _ in 0..2 {
            let check: CheckResult = serde_json::from_value(record.clone()).unwrap();
            assert_eq!(check.expected, Some(Value::Null));
            assert_eq!(check.actual.as_ref(), record.get("actual"));
            assert_eq!(serde_json::to_value(check).unwrap(), record);
            record["actual"] = Value::Null;
        }
    }
}
