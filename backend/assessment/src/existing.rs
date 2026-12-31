use airstrike_discovery::{Companion, ExistingTest, Inventory};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Upstream evidence. The product's name identifies the registered source
/// without publishing its absolute checkout path or remote credentials.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Existing {
    pub schema_version: u32,
    pub source_revision: String,
    pub repository: String,
    pub access: String,
    pub tests: Vec<ExistingTest>,
    pub companions: Vec<Companion>,
    pub suites: Vec<ExistingSuite>,
    pub gaps: Vec<String>,
}

/// One source file and runner. test_ids refer to ExistingTest.id. Native
/// test names are separate because discovery cannot establish collection.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExistingSuite {
    pub path: String,
    pub runner: String,
    pub implementation: String,
    pub owner: String,
    pub executor: String,
    pub status: String,
    pub fixtures: Vec<String>,
    pub test_ids: Vec<String>,
    pub checks: Vec<String>,
    pub limits: Vec<String>,
}

impl Existing {
    /// Withheld access is a distinct result, even if no checkout was provided.
    pub fn unavailable(repository: &str, revision: &str, withheld: bool) -> Self {
        let (access, reason) = if withheld {
            ("withheld", "The user withheld access to existing tests.")
        } else {
            ("unavailable", "No upstream test source was supplied.")
        };
        Self {
            schema_version: 1,
            source_revision: revision.into(),
            repository: repository.into(),
            access: access.into(),
            gaps: vec![reason.into()],
            ..Self::default()
        }
    }

    /// Retain every test, ambiguous file and companion even when analysis
    /// receives no agent turns. Never treat a blind scan as an empty suite.
    pub fn from_inventory(repository: &str, revision: &str, index: Inventory) -> Result<Self> {
        ensure!(
            !index.blind,
            "upstream inventory requires an authorized test scan"
        );
        let mut groups = BTreeMap::<(&str, &str), Vec<&ExistingTest>>::new();
        let mut found = BTreeSet::new();
        for test in &index.tests {
            found.insert(test.path.as_str());
            groups
                .entry((&test.path, &test.runner))
                .or_default()
                .push(test);
        }
        for file in &index.files {
            if file.kind == "test" && !found.contains(file.path.as_str()) {
                groups.entry((&file.path, "unknown")).or_default();
            }
        }
        let suites: Vec<_> = groups
            .into_iter()
            .map(|((path, runner), tests)| {
                let mut fixtures = BTreeSet::new();
                let mut checks = BTreeSet::new();
                let mut limits =
                    BTreeSet::from(["Collection and execution are unverified.".into()]);
                for test in &tests {
                    fixtures.extend(test.fixtures.iter().cloned());
                    checks.extend(test.checks.iter().cloned());
                    limits.extend(test.limits.iter().cloned());
                }
                let status = if tests.is_empty() {
                    limits.insert("No recognized native IDs. The file can be a helper.".into());
                    "unknown"
                } else {
                    "source"
                };
                ExistingSuite {
                    path: path.into(),
                    runner: runner.into(),
                    implementation: "unknown".into(),
                    owner: "unknown".into(),
                    executor: "unknown".into(),
                    status: status.into(),
                    fixtures: fixtures.into_iter().collect(),
                    test_ids: tests.iter().map(|t| t.id.clone()).collect(),
                    checks: checks.into_iter().collect(),
                    limits: limits.into_iter().collect(),
                }
            })
            .collect();
        let mut companions = index.companions;
        companions
            .sort_by(|a, b| (&a.path, a.line, &a.reference).cmp(&(&b.path, b.line, &b.reference)));
        companions
            .dedup_by(|a, b| a.path == b.path && a.line == b.line && a.reference == b.reference);
        let mut gaps: Vec<String> = index
            .gaps
            .into_iter()
            .map(|g| format!("{}: {}", g.path, g.reason))
            .collect();
        if suites.is_empty() {
            gaps.push("No test files were recognized in the permitted source.".into());
        }
        Ok(Self {
            schema_version: 1,
            source_revision: revision.into(),
            repository: repository.into(),
            access: "source".into(),
            suites,
            tests: index.tests,
            companions,
            gaps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_discovery::SourceFile;

    #[test]
    fn no_access_and_no_findings_are_different() {
        assert_eq!(Existing::unavailable("App", "v1", true).access, "withheld");
        assert_eq!(
            Existing::unavailable("App", "v1", false).access,
            "unavailable"
        );
        assert!(Existing::from_inventory("App", "v1", Inventory::default()).is_err());
        let scan = Inventory {
            blind: false,
            ..Inventory::default()
        };
        let result = Existing::from_inventory("App", "v1", scan).unwrap();
        assert_eq!(result.access, "source");
        assert!(result.suites.is_empty());
        assert!(!result.gaps.is_empty());
    }

    #[test]
    fn tests_link_by_scanner_id_and_unmatched_files_survive_roundtrip() {
        let test = |id: &str| ExistingTest {
            id: id.into(),
            native_id: "same name".into(),
            path: "tests/list.py".into(),
            runner: "pytest".into(),
            checks: vec!["count == 2".into()],
            ..ExistingTest::default()
        };
        let file = |path: &str| SourceFile {
            path: path.into(),
            kind: "test".into(),
            language: "python".into(),
            bytes: 18,
            lines: 1,
            digest: "digest".into(),
        };
        let index = Inventory {
            blind: false,
            tests: vec![test("first"), test("second")],
            files: vec![file("tests/list.py"), file("tests/other.py")],
            ..Inventory::default()
        };
        let result = Existing::from_inventory("App", "v1", index).unwrap();
        let saved = serde_json::to_string(&result).unwrap();
        let record: Existing = serde_json::from_str(&saved).unwrap();
        assert_eq!(record.suites.len(), 2);
        assert_eq!(record.suites[0].test_ids, ["first", "second"]);
        assert_eq!(record.suites[0].checks, ["count == 2"]);
        assert_eq!(record.suites[1].status, "unknown");
        assert_eq!(record.tests.len(), 2);
    }
}
