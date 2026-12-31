//! The maintenance worker receives identities and outcomes. Deserialize only
//! those fields so a richer API response cannot forward logs or observations.

use airstrike_runner::Outcome;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Evidence {
    pub current: Option<Run>,
    pub comparison: Option<Run>,
    pub design_digests: BTreeMap<String, String>,
    pub changed_paths: Option<Vec<String>>,
    pub review_only_change: bool,
}

#[derive(Debug, Deserialize)]
pub struct Run {
    pub id: String,
    pub source_revision: String,
    pub test_revision: String,
    design_digests: Option<BTreeMap<String, String>>,
    selection: Selection,
    result: Option<Results>,
}

#[derive(Debug, Deserialize)]
struct Selection {
    purpose: Purpose,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Purpose {
    Pr,
    Merge,
    Broader,
    Release,
}

#[derive(Debug, Deserialize)]
struct Results {
    results: Vec<Row>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Row {
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub target: String,
    pub build: String,
    pub outcome: Outcome,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Attempt {
    pub attempt: u32,
    pub native_attempt: u32,
    pub outcome: Outcome,
    pub cleanup: Option<Outcome>,
    pub checks: Vec<Check>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Check {
    pub check_id: String,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub struct Issue<'a> {
    pub run: &'a Run,
    pub row: &'a Row,
    pub focus: Option<Focus<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Focus<'a> {
    pub run: &'a Run,
    pub selected: Option<&'a Row>,
}

impl Issue<'_> {
    pub fn omitted(&self) -> bool {
        self.focus.is_some_and(|focus| focus.selected.is_none())
    }
}

impl Row {
    fn key(&self) -> (&str, u32, &str, &str) {
        (&self.case_id, self.revision, &self.variant_id, &self.target)
    }

    /// Retain earlier failures even when the last attempt passed.
    pub fn first_failure(&self) -> Option<&Attempt> {
        self.attempts
            .iter()
            .filter(|a| {
                a.outcome == Outcome::Failed
                    || a.cleanup == Some(Outcome::Failed)
                    || a.checks.iter().any(|c| c.outcome == Outcome::Failed)
            })
            .min_by_key(|a| a.attempt)
    }

    fn failed(&self) -> bool {
        self.outcome == Outcome::Failed || self.first_failure().is_some()
    }

    fn needs_review(&self) -> bool {
        self.outcome != Outcome::Passed
            || self.attempts.iter().any(|a| {
                a.outcome != Outcome::Passed
                    || a.cleanup.is_some_and(|c| c != Outcome::Passed)
                    || a.checks.iter().any(|c| c.outcome != Outcome::Passed)
            })
    }
}

impl Run {
    fn focused(&self) -> bool {
        matches!(self.selection.purpose, Purpose::Pr | Purpose::Merge)
    }

    fn rows(&self) -> &[Row] {
        self.result.as_ref().map_or(&[], |r| &r.results)
    }
}

impl Evidence {
    /// The suite setup and fixture contents can change without a new case
    /// number. Only legacy runs without a digest map can use the Git revision.
    pub fn matches_design(&self, issue: &Issue<'_>, test_revision: &str) -> bool {
        let id = &issue.row.case_id;
        let Some(current) = self.design_digests.get(id) else {
            return false;
        };
        let matches = |run: &Run| match &run.design_digests {
            Some(frozen) => frozen.get(id) == Some(current),
            None => !test_revision.is_empty() && run.test_revision == test_revision,
        };
        matches(issue.run) && issue.focus.is_none_or(|focus| matches(focus.run))
    }

    pub fn has_records(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|run| !run.rows().is_empty())
    }

    /// Pair broad failures with the matching focused selection. Preserve
    /// disagreement separately from omitted work, regardless of run order.
    pub fn issues(&self) -> Vec<Issue<'_>> {
        let Some(current) = &self.current else {
            return vec![];
        };
        let pair = self.comparison.as_ref().filter(|other| {
            current.focused() != other.focused()
                && !current.source_revision.is_empty()
                && !current.test_revision.is_empty()
                && current.source_revision == other.source_revision
                && current.test_revision == other.test_revision
                && !current.rows().is_empty()
                && !other.rows().is_empty()
        });
        let mut issues = BTreeMap::new();
        for row in current.rows().iter().filter(|row| row.needs_review()) {
            issues.insert(
                row.key(),
                Issue {
                    run: current,
                    row,
                    focus: None,
                },
            );
        }
        if let Some(other) = pair {
            let (focused, broad) = if current.focused() {
                (current, other)
            } else {
                (other, current)
            };
            let mut targets = BTreeMap::new();
            let mut revisions = BTreeMap::new();
            let mut selected = BTreeMap::new();
            for row in focused.rows() {
                targets.insert(row.target.as_str(), row.build.as_str());
                revisions.insert(row.case_id.as_str(), row.revision);
                selected.insert(row.key(), row);
            }
            for row in broad.rows() {
                let peer = selected.get(&row.key()).copied();
                if row.build.is_empty()
                    || targets.get(row.target.as_str()).copied() != Some(row.build.as_str())
                    || revisions
                        .get(row.case_id.as_str())
                        .is_some_and(|r| *r != row.revision)
                    || !row.failed()
                    || peer.is_some_and(Row::failed)
                {
                    continue;
                }
                issues.insert(
                    row.key(),
                    Issue {
                        run: broad,
                        row,
                        focus: Some(Focus {
                            run: focused,
                            selected: peer,
                        }),
                    },
                );
            }
        }
        issues.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn run(purpose: &str, variant: &str) -> Value {
        json!({"id":purpose,"selection":{"purpose":purpose},"source_revision":"S","test_revision":"T",
            "result":{"results":[{"case_id":"rename","revision":2,"variant_id":variant,"target":"api",
                "build":"A","outcome":"passed","attempts":[{"attempt":1,"native_attempt":1,
                "outcome":"passed","checks":[]}]}]}})
    }

    fn broad() -> Value {
        let mut run = run("broader", "viewer");
        run["result"]["results"][0]["attempts"] = json!([
            {"attempt":1,"native_attempt":1,"outcome":"failed","cleanup":"incomplete",
            "checks":[{"check_id":"persist","outcome":"failed","actual":"private"}]},
            {"attempt":2,"native_attempt":1,"outcome":"passed","checks":[]}]);
        run
    }

    #[test]
    fn preserves_broad_failure_after_retry_in_either_order_without_exposing_values() {
        for (current, comparison) in [
            (run("pr", "editor"), broad()),
            (broad(), run("merge", "editor")),
        ] {
            let evidence: Evidence =
                serde_json::from_value(json!({"current":current,"comparison":comparison})).unwrap();
            let issues = evidence.issues();
            assert_eq!(issues.len(), 1);
            let miss = &issues[0];
            assert!(miss.omitted());
            assert!(miss.focus.unwrap().run.focused());
            assert_eq!(miss.run.id, "broader");
            assert_eq!(miss.row.first_failure().unwrap().attempt, 1);
            assert!(!serde_json::to_string(miss.row).unwrap().contains("private"));
        }
    }

    #[test]
    fn a_selection_miss_needs_matching_designs_in_both_runs() {
        let mut focused = run("pr", "editor");
        let mut broader = broad();
        broader["design_digests"] = json!({"rename":"original"});
        for digest in ["original", "changed"] {
            focused["design_digests"] = json!({"rename":digest});
            let evidence: Evidence = serde_json::from_value(json!({
                "current":focused,"comparison":broader,"design_digests":{"rename":"original"}
            }))
            .unwrap();
            let issues = evidence.issues();
            assert!(issues[0].omitted());
            assert_eq!(
                evidence.matches_design(&issues[0], "T2"),
                digest == "original"
            );
        }
    }

    #[test]
    fn selected_but_inconsistent_results_are_not_selection_misses() {
        for status in ["passed", "blocked"] {
            let mut focused = run("pr", "viewer");
            focused["result"]["results"][0]["outcome"] = json!(status);
            for (current, comparison) in [(focused.clone(), broad()), (broad(), focused)] {
                let evidence: Evidence =
                    serde_json::from_value(json!({"current":current,"comparison":comparison}))
                        .unwrap();
                let issues = evidence.issues();
                assert_eq!(issues.len(), 1);
                let issue = &issues[0];
                assert!(!issue.omitted());
                assert_eq!(issue.run.id, "broader");
                assert_eq!(
                    json!(issue.focus.unwrap().selected.unwrap().outcome),
                    status
                );
            }
        }
    }

    #[test]
    fn do_not_blame_selection_for_a_different_build_or_an_unrelated_run() {
        let mut older = run("pr", "editor");
        older["source_revision"] = json!("old");
        let mut different = run("pr", "editor");
        different["result"]["results"][0]["build"] = json!("B");
        let mut stale = run("pr", "editor");
        stale["result"]["results"][0]["revision"] = json!(1);
        for current in [older, different, stale, run("release", "editor")] {
            let evidence: Evidence =
                serde_json::from_value(json!({"current":current,"comparison":broad()})).unwrap();
            assert!(evidence.issues().is_empty());
        }
    }

    #[test]
    fn missing_and_unverified_evidence_never_invent_a_failure() {
        let mut current = run("pr", "editor");
        current["result"]["results"][0]["outcome"] = json!("unverified");
        let evidence: Evidence = serde_json::from_value(json!({"current":current})).unwrap();
        let issues = evidence.issues();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].row.first_failure().is_none());
        assert!(Evidence::default().issues().is_empty());
    }
}
