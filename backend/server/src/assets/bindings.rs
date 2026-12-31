//! A matching numeric revision is insufficient after an external Git edit.
//! Check the design that was present when each binding was introduced.
//! Editing a sibling row or reformatting the file cannot renew a binding.

use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Procedure};
use airstrike_repo::Repo;
use airstrike_runner::Binding;
use anyhow::{Context, Result, ensure};

use super::{Tree, design, design_digest};

type ChangePoint = (usize, String);
type History = BTreeMap<String, Vec<ChangePoint>>;
type StaleBindings = BTreeMap<(String, u32, String), String>;

fn variant(binding: &Binding) -> (String, u32, String) {
    (
        binding.case_id.clone(),
        binding.revision,
        binding.variant_id.clone(),
    )
}

struct Inputs<'a> {
    repo: &'a Repo,
    history: History,
    cases: BTreeMap<&'a str, &'a Case>,
    procedures: BTreeMap<String, &'a Procedure>,
    designs: &'a BTreeMap<String, String>,
}

pub(super) fn load(repo: &Repo, tree: &mut Tree) -> Result<()> {
    let paths: Vec<_> = tree
        .files
        .iter()
        .filter(|path| {
            path.ends_with(".json")
                && path.split_once('/').is_some_and(|(dir, _)| {
                    matches!(
                        dir,
                        "bindings" | "cases" | "suites" | "fixtures" | "procedures"
                    )
                })
        })
        .cloned()
        .collect();
    let mut files = paths
        .iter()
        .filter(|path| path.starts_with("bindings/"))
        .peekable();
    if files.peek().is_none() {
        return Ok(());
    }
    // One history traversal for the snapshot, independent of the variant count.
    let mut history = History::new();
    repo.visit_changes(&tree.revision, &paths, |path, distance, revision| {
        history
            .entry(path.to_owned())
            .or_default()
            .push((distance, revision.to_owned()));
        path.starts_with("bindings/")
    })?;
    ensure!(
        history.len() == paths.len(),
        "Incomplete binding or design history."
    );
    let executable: BTreeSet<_> = tree.journeys.iter().map(|case| &case.id).collect();
    let inputs = Inputs {
        repo,
        designs: &tree.design_digests,
        history,
        cases: tree
            .cases
            .iter()
            .map(|case| (case.id.as_str(), case))
            .collect(),
        procedures: tree
            .procedures
            .iter()
            .map(|p| (p.execution_id(), p))
            .filter(|(id, _)| executable.contains(id))
            .collect(),
    };
    let mut stale = StaleBindings::new();
    for path in files {
        if let Err(error) = inputs.attach(path, &mut tree.bindings, &mut stale) {
            tree.issues.push(format!("{path}: {error:#}"));
        }
    }
    // Reimplementation writes a new profile. Old files remain as history;
    // only variants that still lack a current binding need attention.
    for binding in &tree.bindings {
        stale.remove(&variant(binding));
    }
    tree.issues
        .extend(stale.into_values().collect::<BTreeSet<_>>());
    Ok(())
}

impl Inputs<'_> {
    /// Follow a row only through consecutive versions that contain it. Most
    /// generated files have a single commit and need no historical reads.
    fn origins(&self, path: &str, bindings: &[Binding]) -> Result<Vec<&ChangePoint>> {
        // The executor checks membership. Preserve the saved order outside this lookup.
        fn key(b: &Binding) -> (&str, u32, &str, &str, &str, BTreeSet<&str>) {
            (
                &b.case_id,
                b.revision,
                &b.variant_id,
                &b.profile_id,
                &b.native_id,
                b.check_ids.iter().map(String::as_str).collect(),
            )
        }
        let changes = &self.history[path];
        let mut origins = vec![&changes[0]; bindings.len()];
        let mut pending: Vec<_> = (0..bindings.len()).collect();
        for prior in &changes[1..] {
            if pending.is_empty() {
                break;
            }
            let bytes = self.repo.read(&prior.1, path)?;
            let Ok(rows) = serde_json::from_slice::<Vec<Binding>>(&bytes) else {
                // A broken intermediate file cannot establish a replacement.
                continue;
            };
            let present: BTreeSet<_> = rows.iter().map(key).collect();
            pending.retain(|&i| {
                if !present.contains(&key(&bindings[i])) {
                    return false;
                }
                origins[i] = prior;
                true
            });
        }
        Ok(origins)
    }

    fn attach(
        &self,
        path: &str,
        valid: &mut Vec<Binding>,
        stale: &mut StaleBindings,
    ) -> Result<()> {
        let latest = &self.history[path][0];
        let bindings: Vec<Binding> = serde_json::from_slice(&self.repo.read(&latest.1, path)?)?;
        for binding in &bindings {
            binding.validate()?;
        }
        let mut checked = BTreeMap::new();
        let origins = self.origins(path, &bindings)?;
        for (binding, bound) in bindings.into_iter().zip(origins) {
            let key = (binding.case_id.clone(), binding.revision, bound.0);
            match checked
                .entry(key)
                .or_insert_with(|| self.matches(&binding, bound))
            {
                Ok(true) => valid.push(binding),
                Ok(false) => (),
                Err(error) => {
                    stale.insert(
                        variant(&binding),
                        format!(
                            "{path}: {} revision {}. {error:#}",
                            binding.case_id, binding.revision
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    fn matches(&self, binding: &Binding, bound: &ChangePoint) -> Result<bool> {
        let id = &binding.case_id;
        if let Some(procedure) = self.procedures.get(id) {
            if procedure.revision != binding.revision {
                return Ok(false);
            }
            let path = format!("procedures/{}.json", procedure.id);
            if self.changed(&path, bound.0) {
                let previous: Procedure =
                    serde_json::from_slice(&self.repo.read(&bound.1, &path)?)?;
                ensure!(
                    &previous == *procedure,
                    "Procedure changed. Revise and reimplement it."
                );
            }
            for link in &procedure.steps {
                let source = self
                    .cases
                    .get(link.case_id.as_str())
                    .context("Missing source case.")?;
                self.check_case(source, bound)?;
            }
        } else {
            let case = self
                .cases
                .get(id.as_str())
                .context("No current case or executable procedure.")?;
            if case.revision != binding.revision {
                return Ok(false); // Older bindings remain versioned in their original snapshots.
            }
            self.check_case(case, bound)?;
        }
        Ok(true)
    }

    fn changed(&self, path: &str, distance: usize) -> bool {
        self.history
            .get(path)
            .is_none_or(|changes| changes[0].0 < distance)
    }

    fn check_case(&self, case: &Case, (distance, original): &ChangePoint) -> Result<()> {
        let current = self
            .designs
            .get(&case.id)
            .context("Missing or invalid design references.")?;
        if design::paths(case).any(|path| self.changed(&path, *distance)) {
            ensure!(
                design_digest(self.repo, original, &case.id)? == *current,
                "Design inputs for {} changed. Revise the description and reimplement the test.",
                case.id
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{Acceptance, edit, snapshot::Decisions};
    use airstrike_repo::Change;
    use serde_json::json;

    #[test]
    fn edits_to_a_shared_binding_file_only_rebind_changed_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("app");
        std::fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &temp.path().join("tests"))?;
        let suite = |id: &str, setup: &str| {
            Change::write(
                format!("suites/{id}.json"),
                json!({
                    "schema_version":1,"id":id,"revision":1,"title":id,
                    "purpose":"Read","setup":setup,"boundary":"API","case_ids":[id]
                })
                .to_string(),
            )
        };
        let case = |id: &str| {
            Change::write(
                format!("cases/{id}.json"),
                json!({
                    "schema_version":1,"id":id,"revision":1,"suite_id":id,"title":id,
                    "guarantee":"Owners can read.","basis":"Policy.","risk":"Access denied.",
                    "obligation_ids":["access"],"actor":"Owner","operation":"read","method":"example",
                    "implementation":"service","boundary":"API","setup":"Sign in.","cleanup":"Sign out.",
                    "variants":[{"id":"owner"},{"id":"guest"}],
                    "steps":[{"id":"get","action":"Read","checks":[
                        {"id":"status","observed":"HTTP","comparison":"eq","expected":200,"evidence":"Reply"},
                        {"id":"body","observed":"Text","comparison":"eq","expected":"Read me","evidence":"Reply"}
                    ]}]
                })
                .to_string(),
            )
        };
        let row = |id: &str, variant: &str, test: &str| {
            json!({"profile_id":"api","case_id":id,"revision":1,"variant_id":variant,
                "native_id":format!("tests/read.py::{test}"),"check_ids":["status","body"]})
        };
        let file = "bindings/api.json";
        let mut owner = row("docs", "owner", "test_owner");
        let guest = row("docs", "guest", "test_guest");
        let other = row("notes", "owner", "test_note");
        let initial = json!([owner, guest, other]);
        let bound = repo.commit(
            &repo.init()?,
            "Writer",
            "Bind both suites",
            &[
                suite("docs", "Create a document."),
                case("docs"),
                suite("notes", "Create a note."),
                case("notes"),
                Change::write(file, initial.to_string()),
            ],
        )?;
        let load = |revision| Tree::load(&repo, Some(revision), Decisions::new());
        assert_eq!(load(bound.clone())?.bindings.len(), 3);
        let changed = repo.commit(
            &bound,
            "Designer",
            "Change document setup",
            &[suite("docs", "Start with an archived document.")],
        )?;
        let formatted = repo.commit(
            &changed,
            "Writer",
            "Format bindings",
            &[Change::write(file, serde_json::to_vec_pretty(&initial)?)],
        )?;
        assert_eq!(json!(load(formatted.clone())?.bindings), json!([other]));

        // Accept the new setup. Reordering rows and check IDs cannot renew old code.
        owner["check_ids"] = json!(["body", "status"]);
        let reordered = repo.commit(
            &formatted,
            "Writer",
            "Sort bindings and checks",
            &[Change::write(
                file,
                json!([other, guest, owner]).to_string(),
            )],
        )?;
        let acceptance = Acceptance {
            base: reordered.clone(),
            case_id: "docs".into(),
            revision: 1,
            reason: "Review archived access".into(),
        };
        let decisions = Decisions::from([("docs".into(), 1, acceptance.validate(&repo)?)]);
        let accepted = Tree::load(&repo, Some(reordered.clone()), decisions)?;
        assert_eq!(accepted.accepted["docs"], 1);
        assert_eq!(json!(accepted.bindings), json!([other]));

        // The two document variants now have different implementation dates.
        let replacement = row("docs", "guest", "test_archived_guest");
        let revised = repo.commit(
            &reordered,
            "Writer",
            "Replace only the guest test",
            &[Change::write(
                file,
                json!([replacement, other, owner]).to_string(),
            )],
        )?;
        let tree = load(revised)?;
        assert_eq!(json!(tree.bindings), json!([replacement, other]));
        assert!(
            tree.issues
                .iter()
                .any(|s| s.contains("Design inputs for docs changed"))
        );
        assert_eq!(load(bound)?.bindings.len(), 3);
        Ok(())
    }

    #[test]
    fn external_edits_do_not_attach_old_code_to_a_new_design_with_the_same_number() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("app");
        std::fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &temp.path().join("tests"))?;
        let suite = |title: &str, setup: &str| {
            Change::write(
                "suites/docs.json",
                json!({
                    "schema_version":1,"id":"docs","revision":1,"title":title,
                    "purpose":"Read","setup":setup,"boundary":"API","case_ids":["read"]
                })
                .to_string(),
            )
        };
        let case = |action: &str| {
            let data = json!({
                "schema_version":1,"id":"read","revision":1,"suite_id":"docs","title":"Read",
                "guarantee":"The owner can read.","basis":"Policy.","risk":"Access denied.",
                "obligation_ids":["access"],"actor":"Owner","operation":"read","method":"example",
                "implementation":"service","boundary":"API","setup":"Sign in.","cleanup":"Sign out.",
                "fixtures":{"record":"1"},"rules":{"ok":"1"},"variants":[{"id":"default"}],
                "steps":[{"id":"fetch","action":action,"checks":[{"id":"status","observed":"HTTP",
                    "comparison":"eq","expected":{"$rule":"ok"},"evidence":"Reply"}]}]
            });
            Change::write("cases/read.json", data.to_string())
        };
        let journey = |outcome: &str| {
            let data = json!({
                "schema_version":1,"id":"view","revision":1,"title":"View","interface":"API",
                "outcome":outcome,"setup":"Sign in.","cleanup":"Sign out.",
                "steps":[{"case_id":"read","revision":1,"variant_id":"default","step_id":"fetch",
                    "before":"signed in","after":"displayed"}]
            });
            Change::write("procedures/view.json", data.to_string())
        };
        let fixture = |name: &str| {
            Change::write(
                "fixtures/record.json",
                json!({"id":"record","version":"1","name":name}).to_string(),
            )
        };
        let rule = |status: u32| {
            Change::write(
                "fixtures/rules/ok.json",
                json!({"id":"ok","version":"1","expected":status}).to_string(),
            )
        };
        let originals = [
            suite("Documents", "Create a document."),
            case("Get document."),
            journey("Visible"),
            fixture("Draft"),
            rule(200),
        ];
        let before = repo.commit(
            &repo.init()?,
            "Designer",
            "Describe read access",
            &originals,
        )?;
        let accepted = Acceptance {
            base: before.clone(),
            case_id: "read".into(),
            revision: 1,
            reason: "OK".into(),
        };
        let decisions = Decisions::from([("read".into(), 1, accepted.validate(&repo)?)]);
        let binding = |id: &str, check: &str| {
            json!({
                "profile_id":"reader","case_id":id,"revision":1,"variant_id":"default",
                "native_id":format!("tests/read.py::{id}"),"check_ids":[check]
            })
        };
        let bound = repo.commit(
            &before,
            "Writer",
            "Implement both tests",
            &[Change::write(
                "bindings/reader.json",
                json!([
                    binding("read", "status"),
                    binding("journey.view", "1.status")
                ])
                .to_string(),
            )],
        )?;
        let load = || Tree::load(&repo, None, decisions.clone());
        assert_eq!(load()?.bindings.len(), 2);

        let unrelated = repo.commit(
            &bound,
            "Designer",
            "Rename the suite",
            &[
                suite("Records", "Create a document."),
                Change::write("docs/README.md", "Read records."),
            ],
        )?;
        let unchanged = load()?;
        let original = design_digest(&repo, &bound, "read")?;
        assert_eq!(original.len(), 64);
        assert_eq!(unchanged.design_digests["read"], original);
        let journey_design = &unchanged.design_digests["journey.view"];
        assert_eq!(journey_design.len(), 64);
        assert_eq!(
            Tree::load(&repo, Some(bound.clone()), Decisions::new())?
                .design_digests
                .get("journey.view"),
            Some(journey_design)
        );
        assert_eq!(unchanged.accepted["read"], 1);
        assert_eq!(unchanged.bindings.len(), 2);
        repo.commit(
            &unrelated,
            "Designer",
            "Edit only the procedure",
            &[journey("Different outcome")],
        )?;
        let independent = load()?;
        assert_ne!(
            independent.design_digests.get("journey.view"),
            Some(journey_design)
        );
        assert_eq!(independent.design_digests["read"], original);
        assert_eq!(independent.bindings.len(), 1);
        assert_eq!(independent.bindings[0].case_id, "read");
        assert_eq!(independent.accepted["read"], 1);
        repo.commit(&repo.head()?, "Designer", "Restore", &originals)?;

        for change in [
            fixture("Final"),
            rule(204),
            suite("Documents", "Start empty."),
            case("Get by name."),
            Change::delete("fixtures/record.json"),
            Change::delete("cases/read.json"),
        ] {
            let revision = repo.commit(
                &repo.head()?,
                "Designer",
                "Change a pinned input",
                &[change],
            )?;
            let stale = load()?;
            assert_ne!(stale.design_digests.get("read"), Some(&original));
            assert_ne!(
                stale.design_digests.get("journey.view"),
                Some(journey_design)
            );
            assert!(stale.accepted.is_empty());
            assert!(stale.bindings.is_empty(), "{:?}", stale.bindings);
            assert!(
                stale
                    .issues
                    .iter()
                    .any(|m| m.contains("bindings/reader.json"))
            );
            repo.commit(&revision, "Designer", "Restore", &originals)?;
            assert_eq!(load()?.bindings.len(), 2);
        }
        let revised = repo.commit(
            &repo.head()?,
            "Designer",
            "Change setup",
            &[fixture("Published")],
        )?;
        let mut replacement = binding("read", "status");
        replacement["profile_id"] = json!("replacement");
        repo.commit(
            &revised,
            "Writer",
            "Reimplement read after setup changed",
            &[Change::write(
                "bindings/replacement.json",
                json!([replacement]).to_string(),
            )],
        )?;
        let updated = load()?;
        assert!(!updated.bindings_unavailable);
        assert_eq!(updated.bindings.len(), 1);
        assert_eq!(updated.bindings[0].profile_id, "replacement");
        assert_eq!(updated.issues.len(), 1, "{:?}", updated.issues);
        assert!(updated.issues[0].contains("journey.view"));
        let invalid = repo.commit(
            &repo.head()?,
            "Designer",
            "Remove a rule's expected result",
            &[Change::write(
                "fixtures/rules/ok.json",
                r#"{"id":"ok","version":"1"}"#,
            )],
        )?;
        let draft = load()?;
        assert!(draft.journeys.is_empty());
        assert!(draft.bindings.is_empty());
        assert!(
            draft.diagnostics["read"]
                .iter()
                .any(|d| d.message.contains("expected value"))
        );
        assert!(
            Acceptance {
                base: invalid,
                ..accepted
            }
            .validate(&repo)
            .is_err()
        );

        let frozen = Tree::load(&repo, Some(bound.clone()), decisions)?;
        assert_eq!(frozen.bindings.len(), 2);
        assert_eq!(frozen.accepted["read"], 1);
        for description in [&frozen.cases[0], &frozen.journeys[0]] {
            let reviewed = design::with_rules(&repo, &bound, description)?;
            assert_eq!(reviewed.steps[0].checks[0].expected, Some(json!(200)));
            assert_eq!(
                description.steps[0].checks[0].expected,
                Some(json!({"$rule":"ok"}))
            );
        }
        let actions = edit::review_procedure(&repo, &bound, &frozen.procedures[0])?;
        assert_eq!(actions[0].step.checks[0].expected, Some(json!(200)));
        Ok(())
    }
}
