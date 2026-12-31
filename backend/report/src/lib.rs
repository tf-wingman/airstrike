//! Deterministic reports from frozen inputs. Product templates contain data only.
//! The caller owns revision selection, evidence availability and persistence.

mod coverage;
mod layout;
mod render;
mod template;
mod timeline;

pub use coverage::{Coverage, coverage};
pub use render::render;
pub use template::*;
pub use timeline::render_log;

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write};

/// The frozen design records which variants and behavior checks verify one
/// obligation. A later suite or case edit cannot weaken these requirements.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RequiredLink {
    pub case_id: String,
    pub revision: u32,
    pub variant_ids: Vec<String>,
    pub check_ids: Vec<String>,
}

/// Frozen plan and review facts supplied by the backend.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportMeta {
    pub product: String,
    pub scope: String,
    pub trigger: String,
    pub theme: String,
    /// Include only exact accepted revisions, including referenced rules and fixtures.
    pub accepted: BTreeMap<String, u32>,
    /// All required IDs in the plan before filtering or budget limits.
    pub required_obligations: Vec<String>,
    /// Exact planned links and unresolved scope decisions by obligation ID.
    pub required_links: BTreeMap<String, RequiredLink>,
    pub plan_gaps: BTreeMap<String, String>,
    /// Derived journey case ID to the source procedure at the test revision.
    pub journey_sources: BTreeMap<String, String>,
    pub omissions: Vec<String>,
    /// Run-relative paths that the backend found missing.
    pub unavailable: Vec<String>,
    /// Number of directories from the report to the root of this run.
    pub output_depth: usize,
}

impl ReportMeta {
    /// Only the trusted report directory can contribute parent path components.
    /// Treat segment bytes as file names, never as pre-encoded URLs.
    pub fn evidence_url(&self, path: &str) -> Option<String> {
        if path.contains(['\\', ':'])
            || path.contains(char::is_control)
            || path
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.'))
            || self.unavailable.iter().any(|missing| missing == path)
        {
            return None;
        }
        let mut url = "../".repeat(self.output_depth);
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                url.push(char::from(byte));
            } else {
                write!(url, "%{byte:02X}").unwrap();
            }
        }
        Some(url)
    }
}

/// Case and variant counts are distinct IDs. Outcomes count target assignments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub cases: usize,
    pub variants: usize,
    pub trials: u64,
    pub attempts: usize,
    pub discovered: usize,
    pub collected: usize,
    pub selected: usize,
    pub started: usize,
    pub checked: usize,
    pub completed: usize,
    pub passed: usize,
    pub failed: usize,
    pub blocked: usize,
    pub skipped: usize,
    pub incomplete: usize,
    pub unverified: usize,
    /// Earlier saved counts have no denominator. Zero means an empty set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_obligations: Option<usize>,
    pub required_gaps: usize,
}

/// One deterministic report in two formats. Raw events stay in the workspace.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rendered {
    pub summary_md: String,
    pub summary_html: String,
    pub report_md: String,
    pub report_html: String,
    #[serde(skip)]
    pub log_md: String,
    pub counts: Counts,
}

impl Rendered {
    /// Write these to the run's Git-ignored output directory.
    pub fn files(&self) -> [(&'static str, &str); 5] {
        [
            ("summary.md", &self.summary_md),
            ("summary.html", &self.summary_html),
            ("report.md", &self.report_md),
            ("report.html", &self.report_html),
            ("log.md", &self.log_md),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_evidence_can_be_linked() {
        let meta = ReportMeta {
            output_depth: 1,
            unavailable: vec!["lost.log".into()],
            ..Default::default()
        };
        for path in [
            "",
            "/root",
            "../outside",
            "tmp//x",
            "x/./y",
            "x/../y",
            "x\\y",
            "javascript:alert(1)",
            "https://host",
            "a/.git/HEAD",
            "a\nx",
            "lost.log",
        ] {
            assert_eq!(meta.evidence_url(path), None);
        }
        assert_eq!(
            meta.evidence_url("attempt/a #1(é)%2f.png").as_deref(),
            Some("../attempt/a%20%231%28%C3%A9%29%252f.png")
        );
    }

    #[test]
    fn workspace_files_include_logs_but_serialized_reports_omit_them() {
        let output = Rendered {
            summary_md: "short".into(),
            summary_html: "summary".into(),
            report_md: "long".into(),
            report_html: "detail".into(),
            log_md: "local events".into(),
            counts: Counts::default(),
        };
        let serialized = serde_json::to_string(&output).unwrap();
        assert!(!serialized.contains("local events"));
        assert!(output.files().contains(&("log.md", "local events")));
    }
}
