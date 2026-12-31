//! Native test identities, invocation plans and evidence parsers.
//!
//! The executor supplies authorized selections and supervises processes. This
//! crate does no I/O and never runs commands from a test repository.

mod discovery;
mod invocation;
mod native;
mod parse;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runner {
    Pytest,
    Cargo,
    Playwright,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Failed,
    Blocked,
    Skipped,
    Incomplete,
    Unverified,
}

/// A versioned native adapter and its requested limits. A profile cannot grant access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunProfile {
    pub schema_version: u32,
    pub id: String,
    pub runner: Runner,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub retries: u32,
}

fn default_timeout() -> u64 {
    300
}

/// Maps a specific case revision and variant to one collected test in a profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub profile_id: String,
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub native_id: String,
    pub check_ids: Vec<String>,
}

/// A shell-free command. The worker adds input files under /work and reads
/// optional UTF-8 outputs under /output in a fresh sandbox for each invocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invocation {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub files: BTreeMap<String, String>,
    pub report: Option<String>,
    pub events: Option<String>,
}

/// A test-supplied observation. The worker reconciles it against the frozen check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// One-based events.jsonl line assigned by the parser, never by the test.
    #[serde(skip)]
    pub line: usize,
    pub step_id: String,
    pub check_id: String,
    pub actual: Value,
    pub outcome: Outcome,
    #[serde(default)]
    pub reason: String,
}

/// Native evidence for a single attempt. Attempt numbers start at one within
/// this invocation. A native pass on its own establishes no individual check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub native_id: String,
    pub attempt: u32,
    pub outcome: Outcome,
    pub reason: String,
    pub observations: Vec<Observation>,
    pub captures: BTreeMap<String, Value>,
    /// Number of earlier observations in this attempt when each capture arrived.
    #[serde(default)]
    pub capture_offsets: BTreeMap<String, usize>,
    /// Unavailable reporter attachments. These are display labels only.
    pub attachments: Vec<String>,
    pub duration_ms: Option<u64>,
    pub cleanup: Option<Outcome>,
    pub started: bool,
    pub trials: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Parsed {
    pub attempts: Vec<Attempt>,
    pub unknown: Vec<String>,
    pub issues: Vec<String>,
    /// Native verdicts exist independently of a runner-wide error.
    #[serde(default)]
    pub session_error: bool,
}

#[cfg(test)]
fn profile(runner: Runner) -> RunProfile {
    serde_json::from_value(serde_json::json!({
        "schema_version":1, "id":"example", "runner":runner
    }))
    .unwrap()
}
