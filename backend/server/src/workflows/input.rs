//! Build one disposable input snapshot per assignment. The agent sees only the
//! project metadata and the evidence a stage selects from this snapshot.
use super::{
    proposal::{MAINTENANCE, permits_input},
    state::{Assignment, Kind},
    store::Workflow,
};
use airstrike_discovery::{ExecutionScope, Options, redact};
use airstrike_harness::Project;
use airstrike_repo::Repo;
use anyhow::Result;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub(super) struct Snapshot {
    pub project: Project,
    pub source: Option<PathBuf>,
    pub tests: PathBuf,
    pub evidence: Value,
    pub directory: TempDir,
}

fn permitted(kind: Kind, project: &Project) -> Result<ExecutionScope> {
    ExecutionScope::new(&Options {
        blind: kind == Kind::Understand || !project.inspect_tests,
        include: project.include.clone(),
        exclude: project.exclude.clone(),
        ..Default::default()
    })
}

/// The independent inspection stage has its own slot. Other work can use all
/// available workers after the two inventories join.
fn parallel(kind: Kind, max: usize, inspect: bool) -> usize {
    match kind {
        Kind::Inspect => 1,
        Kind::Understand if inspect => max.saturating_sub(1).max(1),
        _ => max,
    }
}

// The independent inventories never read test assets. A sibling inventory
// commit advances the write precondition, but does not change their inputs.
fn test_input(kind: Kind, original: &str, current: &str) -> String {
    match kind {
        Kind::Understand | Kind::Inspect => original.to_owned(),
        _ => current.to_owned(),
    }
}

// A preceding review can commit its own proposal while later reports wait.
// Keep both commit IDs. Any other managed change still needs review.
fn review_only(repo: &Repo, base: &str, head: &str) -> bool {
    repo.diff_paths(base, head)
        .is_ok_and(|paths| paths.iter().all(|path| path == MAINTENANCE))
}

fn export(
    repo: &Repo,
    kind: Kind,
    project: &Project,
    root: &Path,
) -> Result<(Option<PathBuf>, PathBuf)> {
    let tests = root.join("tests");
    if matches!(kind, Kind::Understand | Kind::Inspect) {
        std::fs::create_dir(&tests)?;
    } else {
        repo.materialize_if(&project.test_revision, &tests, |path| {
            permits_input(kind, path)
        })?;
    }
    if project.source_revision.is_empty()
        || matches!(kind, Kind::Scope | Kind::Maintain)
        || (kind == Kind::Inspect && !project.inspect_tests)
    {
        return Ok((None, tests));
    }
    let source = root.join("source");
    let scope = permitted(kind, project)?;
    repo.materialize_source_if(&project.source_revision, &source, |path| {
        scope.permits(path)
    })?;
    Ok((Some(source), tests))
}

pub(super) fn prepare(
    scratch: &Path,
    repo: &Repo,
    flow: &Workflow,
    item: &Assignment,
    mut evidence: Value,
) -> Result<Snapshot> {
    let directory = tempfile::Builder::new()
        .prefix("assignment-")
        .tempdir_in(scratch)?;
    let settings = &flow.settings;
    let mut notes = redact(&settings.notes);
    if !flow.instruction.is_empty() {
        notes.push_str("\nWorkflow request\n");
        notes.push_str(&redact(&flow.instruction));
    }
    let mut project = Project {
        name: settings.name.clone(),
        source_revision: flow.source_revision.clone(),
        test_revision: test_input(item.stage, &flow.base, &item.base),
        inputs: serde_json::to_value(&settings.inputs)?,
        notes,
        include: settings.include.clone(),
        exclude: settings.exclude.clone(),
        inspect_tests: settings.inspect_tests,
        targets: flow.targets.clone(),
        max_cases: flow.budget.max_cases,
        parallel: parallel(item.stage, flow.budget.parallel, settings.inspect_tests),
        runner_secs: flow.budget.runner_secs,
        timeout_secs: flow.budget.timeout_secs,
    };
    if item.stage == Kind::Maintain
        && let Some(base) = evidence["current"]["test_revision"].as_str()
        && base != project.test_revision
    {
        evidence["review_only_change"] = review_only(repo, base, &project.test_revision).into();
    }
    if item.stage == Kind::Maintain
        && let Some(current) = repo.source_head()?
    {
        let scope = permitted(item.stage, &project)?;
        let changed = repo.source_changed(&flow.source_revision, &current)?;
        evidence["changed_paths"] = serde_json::to_value(
            changed
                .into_iter()
                .filter(|path| scope.permits(path))
                .collect::<Vec<_>>(),
        )?;
        project.source_revision = current;
    }
    let (source, tests) = export(repo, item.stage, &project, directory.path())?;
    Ok(Snapshot {
        project,
        source,
        tests,
        evidence,
        directory,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;
    use std::fs;

    #[test]
    fn scope_and_role_apply_before_exporting_source_and_test_assets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("app");
        let src = dir.path().join("product");
        fs::create_dir(&app)?;
        let source = Repo::open(&app, None, &src)?;
        let source_revision = source.commit(
            &source.init()?,
            "Test",
            "Add inputs",
            &[
                Change::write("docs/public.md", "public"),
                Change::write("docs/private.md", "private"),
                Change::write("tests/old.py", "old"),
            ],
        )?;
        let repo = Repo::open(&app, Some(&src), &dir.path().join("product-tests"))?;
        let test_revision = repo.commit(
            &repo.init()?,
            "Test",
            "Add prior test assets",
            &[
                Change::write("analysis/assessment.json", "{}"),
                Change::write("tests/old.py", "code"),
            ],
        )?;
        let mut project = Project {
            source_revision,
            test_revision,
            inspect_tests: true,
            exclude: vec!["docs/private.md".into()],
            ..Default::default()
        };
        let first = tempfile::tempdir_in(dir.path())?;
        let (tree, tests) = export(&repo, Kind::Understand, &project, first.path())?;
        let tree = tree.unwrap();
        assert!(tree.join("docs/public.md").exists());
        assert!(!tree.join("docs/private.md").exists());
        assert!(!tree.join("tests/old.py").exists());
        assert_eq!(tests.read_dir()?.count(), 0);
        let second = tempfile::tempdir_in(dir.path())?;
        let (tree, tests) = export(&repo, Kind::Inspect, &project, second.path())?;
        assert!(tree.unwrap().join("tests/old.py").exists());
        assert_eq!(tests.read_dir()?.count(), 0);
        let third = tempfile::tempdir_in(dir.path())?;
        project.inspect_tests = false;
        let (tree, tests) = export(&repo, Kind::Describe, &project, third.path())?;
        assert!(!tree.unwrap().join("tests/old.py").exists());
        assert!(tests.join("analysis/assessment.json").exists());
        assert!(!tests.join("tests/old.py").exists());
        Ok(())
    }

    #[test]
    fn a_review_commit_does_not_hide_a_changed_test() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("app");
        fs::create_dir(&app)?;
        let repo = Repo::open(&app, None, &dir.path().join("tests"))?;
        let start = repo.init()?;
        let review = repo.commit(
            &start,
            "Test",
            "Review",
            &[Change::write(MAINTENANCE, "{}")],
        )?;
        let edit = repo.commit(
            &review,
            "Test",
            "Edit",
            &[Change::write("tests/case.py", "pass")],
        )?;
        assert!(review_only(&repo, &start, &review));
        assert!(!review_only(&repo, &start, &edit));
        assert!(!review_only(&repo, "unknown", &review));
        Ok(())
    }

    #[test]
    fn sibling_commits_do_not_change_inventory_prompts() {
        for kind in Kind::ALL {
            let before = test_input(kind, "original", "original");
            let after = test_input(kind, "original", "new");
            assert_eq!(
                before == after,
                matches!(kind, Kind::Understand | Kind::Inspect)
            );
        }
    }

    #[test]
    fn single_worker_limit_is_preserved() {
        assert_eq!(parallel(Kind::Understand, 1, true), 1);
        assert_eq!(parallel(Kind::Understand, 4, true), 3);
        assert_eq!(parallel(Kind::Inspect, 4, true), 1);
        assert_eq!(parallel(Kind::Implement, 4, true), 4);
    }
}
