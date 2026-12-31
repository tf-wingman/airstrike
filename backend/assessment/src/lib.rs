//! Product behavior and upstream test evidence are separate, versioned records.
//! The product pass cannot use upstream tests as its list of requirements.

pub mod evidence;
mod existing;
mod inspect;
pub mod interfaces;
pub mod links;
pub use inspect::inspect;
pub mod proposal;
mod understand;
pub use existing::{Existing, ExistingSuite};
use serde::{Deserialize, Serialize};
pub use understand::understand;

pub const INVENTORY_PATH: &str = "inventories/software.json";
pub const ASSESSMENT_PATH: &str = "analysis/assessment.json";
pub const EXISTING_PATH: &str = "inventories/existing.json";

/// One product snapshot. A gap records work the agent could not complete.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub schema_version: u32,
    pub source_revision: String,
    pub summary: String,
    pub operations: Vec<Operation>,
    pub answers: Vec<Answer>,
    pub gaps: Vec<String>,
}

/// A user or program task can cross several scanned surfaces. Keep the effect
/// distinct from the evidence for it and from the proposed failure mode.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub id: String,
    pub title: String,
    pub area: String,
    pub actor: String,
    pub resource: String,
    pub preconditions: String,
    pub action: String,
    pub expected: String,
    pub prohibited: String,
    pub observation: String,
    pub risk: String,
    pub basis: String,
    pub configurations: Vec<String>,
    pub surface_ids: Vec<String>,
    pub evidence: Vec<String>,
    pub questions: Vec<String>,
}

/// An unknown or disputed answer remains distinct from an unexamined question.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub question_id: String,
    pub subject: String,
    pub answer: String,
    pub status: String,
    pub evidence: Vec<String>,
    /// Preserve which files a worker linked in a shared area answer.
    /// Older records and unmerged answers use the flat evidence list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citation_groups: Vec<Vec<String>>,
    pub unresolved: String,
}
