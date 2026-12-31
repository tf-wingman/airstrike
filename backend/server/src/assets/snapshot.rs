//! Rebuild the review view and campaign inputs from one immutable Git snapshot.

use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Diagnostic, Mode, Procedure, Suite};
use airstrike_repo::Repo;
use airstrike_runner::{Binding, RunProfile};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{bindings, design, edit, links};

/// Project-scoped keys returned from the append-only review ledger.
pub(super) type Decisions = BTreeSet<(String, i64, Vec<u8>)>;

#[derive(Debug, Default, Serialize)]
pub(crate) struct Tree {
    pub head: String,
    pub revision: String,
    pub suites: Vec<Suite>,
    pub cases: Vec<Case>,
    pub procedures: Vec<Procedure>,
    pub journeys: Vec<Case>,
    pub journey_sources: BTreeMap<String, String>,
    pub profiles: Vec<RunProfile>,
    pub bindings: Vec<Binding>,
    #[serde(skip)]
    pub(crate) bindings_unavailable: bool,
    pub accepted: BTreeMap<String, u32>,
    pub design_digests: BTreeMap<String, String>,
    pub verified_obligations: BTreeMap<String, Vec<String>>,
    pub link_issues: BTreeMap<String, String>,
    pub diagnostics: BTreeMap<String, Vec<Diagnostic>>,
    pub files: Vec<String>,
    pub issues: Vec<String>,
}

impl Tree {
    pub(super) fn load(
        repo: &Repo,
        revision: Option<String>,
        decisions: Decisions,
    ) -> Result<Self> {
        let head = repo.head()?;
        let revision = revision
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| head.clone());
        let files = repo.list(&revision, "")?;
        let mut tree = Self {
            head,
            revision,
            ..Self::default()
        };
        for path in &files {
            if let Err(error) = tree.read_document(repo, path) {
                // A broken external record cannot hide or grant approval to another case.
                tree.issues.push(format!("{path}: {error:#}"));
            }
        }
        tree.files = files;
        tree.link_reviews(repo, decisions);
        links::annotate(repo, &mut tree);
        tree.link_journeys();
        if let Err(error) = bindings::load(repo, &mut tree) {
            tree.bindings_unavailable = true;
            tree.issues
                .push(format!("Cannot verify test bindings: {error:#}"));
        }
        Ok(tree)
    }

    fn read_document(&mut self, repo: &Repo, path: &str) -> Result<()> {
        let Some((folder, file)) = path.split_once('/') else {
            return Ok(());
        };
        let Some(id) = file.strip_suffix(".json") else {
            return Ok(());
        };
        let data = || repo.read(&self.revision, path);
        match folder {
            "cases" => {
                let case: Case = serde_json::from_slice(&data()?)?;
                ensure!(id == case.id, "Case ID does not match the path.");
                ensure!(
                    !id.starts_with(super::JOURNEY),
                    "IDs starting with journey. are reserved for procedures."
                );
                case.validate(Mode::Draft)?;
                self.cases.push(case);
            }
            "suites" => {
                let suite: Suite = serde_json::from_slice(&data()?)?;
                ensure!(id == suite.id, "Suite ID does not match the path.");
                suite.validate()?;
                self.suites.push(suite);
            }
            "procedures" => {
                let procedure: Procedure = serde_json::from_slice(&data()?)?;
                ensure!(id == procedure.id, "Procedure ID does not match the path.");
                if let Err(error) = edit::resolve_procedure(repo, &self.revision, &procedure) {
                    self.journey_gap(procedure.execution_id(), procedure.id, &error);
                    return Ok(());
                }
                self.procedures.push(procedure);
            }
            "profiles" => {
                let profile: RunProfile = serde_json::from_slice(&data()?)?;
                ensure!(id == profile.id, "Profile ID does not match the path.");
                profile.validate()?;
                self.profiles.push(profile);
            }
            _ => {}
        }
        Ok(())
    }

    fn journey_gap(&mut self, id: String, source: String, error: &anyhow::Error) {
        let message = format!("procedures/{source}.json: {error:#}");
        self.issues.push(message.clone());
        self.diagnostics.insert(
            id,
            vec![Diagnostic {
                path: "steps".into(),
                message,
                blocking: false,
            }],
        );
    }

    /// A historical procedure remains reviewable. Its current execution is a
    /// separate candidate and requires every source pin at this exact snapshot.
    fn link_journeys(&mut self) {
        let mut ids = BTreeSet::new();
        let mut conflicts = BTreeSet::new();
        for procedure in &self.procedures {
            let id = procedure.execution_id();
            if !ids.insert(id.clone())
                || self
                    .files
                    .binary_search(&format!("cases/{id}.json"))
                    .is_ok()
            {
                conflicts.insert(id);
            }
        }
        for index in 0..self.procedures.len() {
            let procedure = &self.procedures[index];
            let id = procedure.execution_id();
            if !conflicts.contains(&id) {
                // A stale pin can still link a reviewer to the original procedure.
                self.journey_sources
                    .insert(id.clone(), procedure.id.clone());
            }
            match self.journey(procedure, &id, &conflicts) {
                Ok((case, digest)) => {
                    self.design_digests.insert(id, digest);
                    self.journeys.push(case);
                }
                Err(error) => self.journey_gap(id, procedure.id.clone(), &error),
            }
        }
    }

    fn journey(
        &self,
        procedure: &Procedure,
        id: &str,
        conflicts: &BTreeSet<String>,
    ) -> Result<(Case, String)> {
        ensure!(
            !conflicts.contains(id),
            "Execution ID {id} conflicts with another record."
        );
        // The writer can replace stale code even when the procedure number
        // is unchanged. Include ordered, fixed-width input fingerprints.
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(procedure)?);
        for (index, step) in procedure.steps.iter().enumerate() {
            let source = self
                .cases
                .iter()
                .find(|case| case.id == step.case_id)
                .with_context(|| format!("Missing source case {}.", step.case_id))?;
            ensure!(
                source.revision == step.revision,
                "Step {} pins {} revision {}. Current revision is {}. Review the link before execution.",
                index + 1,
                source.id,
                step.revision,
                source.revision
            );
            if let Some(problem) = self.diagnostics[&source.id]
                .iter()
                .find(|d| d.path == "references")
            {
                anyhow::bail!("Source case {}: {}", source.id, problem.message);
            }
            digest.update(&self.design_digests[&source.id]);
        }
        Ok((
            procedure.execution_case(&self.cases)?,
            format!("{:x}", digest.finalize()),
        ))
    }

    fn link_reviews(&mut self, repo: &Repo, decisions: Decisions) {
        let suites: BTreeMap<_, _> = self.suites.iter().map(|s| (&s.id, s)).collect();
        for suite in &self.suites {
            if let Err(error) = suite.validate_cases(&self.cases) {
                self.issues
                    .push(format!("suites/{}.json: {error:#}", suite.id));
            }
        }
        for case in &self.cases {
            let mut issues = case.diagnostics();
            let fingerprint = suites
                .get(&case.suite_id)
                .with_context(|| format!("Missing primary suite {}.", case.suite_id))
                .and_then(|suite| design::digest(repo, &self.revision, case, suite));
            match fingerprint {
                Err(err) => issues.push(Diagnostic {
                    path: "references".into(),
                    message: err.to_string(),
                    blocking: false,
                }),
                Ok(digest) => {
                    let identity = (case.id.clone(), i64::from(case.revision), digest.to_vec());
                    if issues.is_empty() && decisions.contains(&identity) {
                        self.accepted.insert(case.id.clone(), case.revision);
                    }
                    self.design_digests
                        .insert(identity.0, format!("{digest:x}"));
                }
            }
            self.diagnostics.insert(case.id.clone(), issues);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{Acceptance, Stale};
    use airstrike_repo::Change;
    use serde_json::json;

    #[test]
    fn rebuild_at_git_revision_without_inheriting_approval_or_losing_pinned_steps() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let repo = Repo::open(&root, None, &temp.path().join("tests")).unwrap();
        let base = repo.init().unwrap();
        let suite = json!({
            "schema_version":1, "id":"documents", "revision":1,"title":"Read documents",
            "purpose":"Read a document.", "boundary":"API","setup":"Sign in.", "case_ids":["read"]
        });
        let mut case = json!({
            "schema_version":1,"id":"read","suite_id":"documents","revision":1,
            "title":"Read a document","obligation_ids":["read-permission"],
            "setup":"Sign in.","actor":"Owner","operation":"read","boundary":"API",
            "guarantee":"The owner can read.","basis":"Owner policy.","risk":"Access denied.",
            "method":"example","implementation":"service","cleanup":"Sign out.",
            "variants":[{"id":"default"}],
            "steps":[{"id":"request","action":"GET the record.","checks":[
                {"id":"status","observed":"HTTP status","comparison":"eq","expected":200,"evidence":"Response"}
            ]}]
        });
        let procedure = json!({
            "schema_version":1,"revision":1,"id":"journey","title":"Read","interface":"API",
            "outcome":"Document seen","setup":"Sign in.","cleanup":"Sign out.",
            "steps":[{"case_id":"read","revision":1,"variant_id":"default","step_id":"request",
                "before":"signed in","after":"read"}]
        });
        let files = [
            Change::write("suites/documents.json", suite.to_string()),
            Change::write("cases/read.json", case.to_string()),
            Change::write("procedures/journey.json", procedure.to_string()),
            Change::write("cases/broken.json", "{ malformed"),
            Change::write(
                "profiles/api.json",
                r#"{"schema_version":1,"id":"api","runner":"pytest"}"#,
            ),
            Change::write(
                "bindings/api.json",
                r#"[{"profile_id":"api","case_id":"read","revision":1,"variant_id":"default","native_id":"test_read.py::test_read","check_ids":["status"]}]"#,
            ),
        ];
        let initial = repo.commit(&base, "Designer", "Design", &files).unwrap();
        let tree = Tree::load(&repo, None, Decisions::new()).unwrap();
        assert_eq!(
            (
                tree.suites.len(),
                tree.cases.len(),
                tree.bindings.len(),
                tree.profiles.len()
            ),
            (1, 1, 1, 1)
        );
        assert!(tree.accepted.is_empty());
        assert!(tree.diagnostics["read"].is_empty());
        assert_eq!(tree.issues.len(), 1);
        assert!(tree.issues[0].contains("cases/broken.json"));
        assert_eq!(tree.journeys.len(), 1, "{:?}", tree.issues);
        let workflow = &tree.journeys[0];
        assert_eq!(tree.journey_sources[&workflow.id], "journey");
        assert_eq!(
            workflow.resolve("default").unwrap().steps[0].checks[0].id,
            "1.status"
        );
        assert!(workflow.obligation_ids.is_empty());
        assert!(
            !tree
                .files
                .iter()
                .any(|path| path == "cases/journey.journey.json")
        );
        let mut review = Acceptance {
            base: initial.clone(),
            case_id: "read".into(),
            revision: 1,
            reason: "Review owner access.".into(),
        };
        let digest = review.validate(&repo).unwrap();
        let accepted = Decisions::from([("read".into(), 1, digest)]);

        case["revision"] = json!(2);
        case["steps"][0]["id"] = json!("updated");
        case["steps"][0]["checks"][0]
            .as_object_mut()
            .unwrap()
            .remove("expected");
        let changed = repo
            .commit(
                &initial,
                "Designer",
                "Revise",
                &[Change::write("cases/read.json", case.to_string())],
            )
            .unwrap();
        let current = Tree::load(&repo, None, accepted.clone()).unwrap();
        assert!(current.accepted.is_empty());
        assert!(review.validate(&repo).is_ok());
        review.base = changed.clone();
        assert!(review.validate(&repo).unwrap_err().is::<Stale>());
        review.revision = 2;
        assert!(review.validate(&repo).is_err());
        assert_eq!(current.procedures.len(), 1);
        assert_eq!(current.journey_sources["journey.journey"], "journey");
        assert!(current.journeys.is_empty());
        assert!(
            current.diagnostics["journey.journey"][0]
                .message
                .contains("pins read revision 1")
        );
        assert!(
            current.diagnostics["read"]
                .iter()
                .any(|d| d.path.contains("expected[status]"))
        );
        let old = Tree::load(&repo, Some(initial.clone()), accepted).unwrap();
        assert_eq!(old.accepted["read"], 1);
        assert!(!old.accepted.contains_key("journey.journey"));
        assert_eq!(old.journeys, tree.journeys);
        assert_eq!((old.revision, old.head), (initial, changed));

        let collision = repo
            .commit(
                &repo.head().unwrap(),
                "Designer",
                "Conflicting imported case",
                &[
                    Change::write(
                        "cases/read.json",
                        serde_json::to_vec(&tree.cases[0]).unwrap(),
                    ),
                    Change::write(
                        "cases/journey.journey.json",
                        serde_json::to_vec(workflow).unwrap(),
                    ),
                ],
            )
            .unwrap();
        let conflicted = Tree::load(&repo, Some(collision), Decisions::new()).unwrap();
        assert!(conflicted.journeys.is_empty());
        assert!(conflicted.journey_sources.is_empty());
        assert_eq!(conflicted.cases.len(), 1);
        assert!(
            conflicted
                .issues
                .iter()
                .any(|issue| issue.contains("conflicts with another record"))
        );
    }
}
