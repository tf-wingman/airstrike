use super::*;
use git2::{RepositoryInitOptions, Signature};
use tempfile::{TempDir, tempdir};

fn workspace() -> Result<(TempDir, Repo)> {
    let tmp = tempdir()?;
    let roots = tmp.path();
    let app = roots.join("airstrike");
    let source = roots.join("source");
    fs::create_dir(&app)?;
    fs::create_dir(&source)?;
    let repo = Repo::open(&app, Some(&source), &roots.join("tests"))?;
    Ok((tmp, repo))
}

fn seed(path: &Path) -> Result<String> {
    let git = Repository::init_opts(path, RepositoryInitOptions::new().external_template(false))?;
    fs::create_dir(path.join("scripts"))?;
    fs::write(path.join("scripts/start"), "original")?;
    fs::write(path.join("other"), "source")?;
    let mut index = git.index()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        fs::set_permissions(
            path.join("scripts/start"),
            fs::Permissions::from_mode(0o755),
        )?;
        symlink("start", path.join("scripts/link"))?;
        index.add_path(Path::new("scripts/link"))?;
    }
    index.add_path(Path::new("scripts/start"))?;
    index.add_path(Path::new("other"))?;
    index.write()?;
    let sig = Signature::now("Ada", "ada@example.org")?;
    let tree = git.find_tree(index.write_tree()?)?;
    Ok(git
        .commit(Some("HEAD"), &sig, &sig, "Seed", &tree, &[])?
        .to_string())
}

#[test]
fn reject_nested_roots_and_shared_git_state() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let source = repo.source().unwrap();
    assert!(Repo::open(&repo.airstrike, Some(source), &source.join("tests")).is_err());
    assert!(Repo::open(&repo.airstrike, Some(&repo.airstrike), repo.tests()).is_err());
    assert!(Repo::open(&repo.airstrike, None, &repo.airstrike.join("case")).is_err());
    assert_eq!(repo.source_head()?, None);
    fs::create_dir(repo.tests())?;
    fs::write(repo.tests().join(".git"), "gitdir: /other")?;
    assert!(Repo::open(&repo.airstrike, None, repo.tests()).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn resolve_aliases_before_ownership_checks() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (tmp, repo) = workspace()?;
    let alias = tmp.path().join("alias");
    symlink(&repo.airstrike, &alias)?;
    assert!(Repo::open(&repo.airstrike, None, &alias.join("tests")).is_err());
    seed(repo.tests())?;
    symlink(
        &repo.airstrike,
        repo.tests().join(".git/objects/info/alternates"),
    )?;
    assert!(repo.head().is_err());
    Ok(())
}

#[test]
fn snapshot_reads_blobs_and_ignores_working_changes() -> Result<()> {
    let (tmp, repo) = workspace()?;
    let source = repo.source().unwrap();
    let input = seed(source)?;
    let test = seed(repo.tests())?;
    fs::write(source.join("scripts/start"), "dirty")?;
    fs::write(repo.tests().join("scripts/new"), "untracked")?;
    assert_eq!(repo.head()?, test);
    assert_eq!(repo.source_head()?.as_deref(), Some(input.as_str()));
    assert_eq!(repo.list_source(&input, "")?, ["other", "scripts/start"]);
    assert_eq!(repo.list(&test, "")?, ["scripts/start"]);
    assert_eq!(repo.list(&test, "scripts/")?, ["scripts/start"]);
    assert_eq!(repo.list(&test, "script")?.len(), 0);
    assert_eq!(repo.read_source(&input, "scripts/start")?, b"original");
    assert!(repo.read(&test, "other").is_err());
    assert!(repo.read(&test, "scripts/link").is_err());
    assert!(repo.read_source(&input, "../escape").is_err());
    assert!(repo.read_source("HEAD", "other").is_err());
    assert_eq!(repo.history("scripts/start", 1)?[0].author, "Ada");
    assert!(repo.history("scripts/absent", 5)?.is_empty());
    let dest = tmp.path().join("snapshot");
    repo.materialize(&test, &dest)?;
    assert!(!dest.join(".git").exists());
    assert!(!dest.join("other").exists());
    assert!(!dest.join("scripts/link").exists());
    assert!(!dest.join("scripts/new").exists());
    assert_eq!(fs::read(dest.join("scripts/start"))?, b"original");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(dest.join("scripts/start"))?
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
    assert!(repo.materialize(&test, &dest).is_err());
    assert!(
        repo.materialize(&test, &repo.airstrike.join("out"))
            .is_err()
    );
    assert!(
        repo.materialize_source(&input, &source.join("out"))
            .is_err()
    );
    let selected = tmp.path().join("scoped");
    repo.materialize_source_if(&input, &selected, |path| path == "other")?;
    assert_eq!(fs::read(selected.join("other"))?, b"source");
    assert!(!selected.join("scripts").exists());
    let copy = tmp.path().join("source-copy");
    repo.materialize_source(&input, &copy)?;
    assert_eq!(fs::read(copy.join("scripts/start"))?, b"original");
    Ok(())
}

const CASE: &str = "cases/one.json";
fn save(repo: &Repo, base: &str, value: &str) -> Result<String> {
    repo.commit(
        base,
        "Editor",
        "Edit case\n\nReason here",
        &[Change::write(CASE, value)],
    )
}

#[test]
fn initialize_and_save_only_requested_changes() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let initial = repo.init()?;
    assert_eq!(repo.init()?, initial);
    assert!(repo.tests().join("runs").is_dir());
    let git = checkout(repo.tests())?;
    assert!(git.is_path_ignored("runs/one/report.html")?);
    fs::write(repo.tests().join("runs/report.html"), "do not commit")?;
    let untracked = repo.tests().join("tests/user.py");
    let staged = repo.tests().join("scripts/work");
    fs::write(&untracked, "keep")?;
    fs::write(&staged, "staged")?;
    let mut index = git.index()?;
    index.add_path(Path::new("scripts/work"))?;
    index.write()?;
    fs::write(&staged, "edited")?;
    let saved = save(&repo, &initial, "draft")?;
    assert_eq!(repo.list(&saved, "")?, [CASE]);
    assert_eq!(fs::read(&staged)?, b"edited");
    assert_eq!(fs::read(&untracked)?, b"keep");
    let git = checkout(repo.tests())?;
    let entry = git.index()?.get_path(Path::new("scripts/work"), 0).unwrap();
    assert_eq!(git.find_blob(entry.id)?.content(), b"staged");
    assert_eq!(git.status_file(Path::new(CASE))?, git2::Status::CURRENT);
    assert!(
        git.find_commit(oid(&saved)?)?
            .tree()?
            .get_name("runs")
            .is_none()
    );
    assert_eq!(save(&repo, &initial, "draft")?, saved);
    let history = repo.history(CASE, 10)?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].author, "Editor");
    assert_eq!(
        history[0].message,
        format!("Edit case\n\nReason here\n\nBase-Revision: {initial}")
    );
    Ok(())
}

#[test]
fn preserve_edits_and_reject_stale_batches_atomically() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let one = save(&repo, &base, "draft")?;
    let two = repo.commit(
        &base,
        "Writer",
        "Add script",
        &[Change::write("scripts/run", "run")],
    )?;
    assert_eq!(repo.read(&two, CASE)?, b"draft");
    let err = repo
        .commit(
            &base,
            "Editor",
            "Save",
            &[
                Change::write("cases/new", "new"),
                Change::write(CASE, "stale"),
            ],
        )
        .unwrap_err();
    assert!(err.is::<Conflict>());
    assert_eq!(repo.head()?, two);
    assert!(!repo.tests().join("cases/new").exists());
    let three = save(&repo, &one, "edited")?;
    assert_eq!(repo.read(&three, "scripts/run")?, b"run");
    assert_eq!(repo.read(&two, CASE)?, b"draft");
    let last = repo.commit(&three, "Editor", "Delete", &[Change::delete(CASE)])?;
    assert_eq!(repo.history(CASE, 10)?.len(), 3);
    let pinned = repo.history_at(&two, CASE, 10)?;
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].revision, one);
    assert!(repo.read(&last, CASE).is_err());
    assert!(!repo.tests().join(CASE).exists());
    Ok(())
}

#[test]
fn reject_dirty_files_staged_edits_and_invalid_paths() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    fs::write(repo.tests().join(CASE), "local")?;
    assert!(save(&repo, &base, "wrong").unwrap_err().is::<Conflict>());
    let checkout = checkout(repo.tests())?;
    let mut index = checkout.index()?;
    index.add_path(Path::new(CASE))?;
    index.write()?;
    fs::remove_file(repo.tests().join(CASE))?;
    assert!(save(&repo, &base, "wrong").unwrap_err().is::<Conflict>());
    for path in [
        "runs/result.html",
        ".gitignore",
        "/cases/file",
        "tests/../escape",
        "tests/.git/config",
        "tests/.env",
        "cases/log.LOG",
        "tests/..\\outside",
    ] {
        assert!(
            repo.commit(&base, "Actor", "Edit", &[Change::write(path, "x")])
                .is_err()
        );
    }
    assert_eq!(repo.head()?, base);
    Ok(())
}

#[test]
fn simultaneous_writers_keep_both_independent_changes() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    std::thread::scope(|scope| -> Result<()> {
        let first = scope.spawn(|| save(&repo, &base, "first"));
        let second = scope.spawn(|| {
            repo.commit(
                &base,
                "Writer",
                "Add",
                &[Change::write("tests/test.py", "second")],
            )
        });
        first.join().unwrap()?;
        second.join().unwrap()?;
        Ok(())
    })?;
    assert_eq!(repo.list(&repo.head()?, "")?, [CASE, "tests/test.py"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn reject_symlinked_writes_into_protected_roots() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    symlink(&repo.airstrike, repo.tests().join("cases/link"))?;
    assert!(
        repo.commit(
            &base,
            "Editor",
            "Save",
            &[Change::write("cases/link/x", "x")]
        )
        .is_err()
    );
    assert!(!repo.airstrike.join("x").exists());
    symlink(repo.source().unwrap(), repo.tests().join(".git/objects/ff"))?;
    assert!(save(&repo, &base, "x").is_err());
    assert_eq!(repo.head()?, base);
    Ok(())
}

#[test]
fn staged_directory_removal_cannot_be_committed_by_a_new_asset() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let child = "fixtures/data/sample";
    let revision = repo.commit(
        &base,
        "Editor",
        "Add fixture",
        &[Change::write(child, "one")],
    )?;
    let git = checkout(repo.tests())?;
    let mut index = git.index()?;
    index.remove_path(Path::new(child))?;
    index.write()?;
    fs::remove_file(repo.tests().join(child))?;
    fs::remove_dir(repo.tests().join("fixtures/data"))?;
    let err = repo
        .commit(
            &revision,
            "Writer",
            "Change fixture",
            &[Change::write("fixtures/data", "replacement")],
        )
        .unwrap_err();
    assert!(err.is::<Conflict>());
    assert_eq!(repo.head()?, revision);
    assert_eq!(repo.read(&revision, child)?, b"one");
    Ok(())
}

#[test]
fn run_evidence_is_immutable_untracked_and_independent_of_git_revisions() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let run = "run_1-2";
    let path = "attempt-1/log.txt";
    assert!(repo.read_output(run, path).is_err());
    assert!(!repo.tests().join("runs").join(run).exists());
    repo.write_output(run, path, b"original")?;
    repo.write_output(run, path, b"original")?;
    assert!(repo.write_output(run, path, b"replaced").is_err());
    assert_eq!(repo.read_output(run, path)?, b"original");
    assert_eq!(repo.head()?, base);
    let next = save(&repo, &base, "draft")?;
    assert_eq!(repo.list(&next, "")?, [CASE]);
    assert_eq!(repo.read_output(run, path)?, b"original");
    for status in checkout(repo.tests())?.statuses(None)?.iter() {
        assert!(
            status.status().is_ignored(),
            "unexpected {:?} {:?}",
            status.path(),
            status.status()
        );
    }
    fs::write(repo.tests().join(".gitignore"), "*.md")?;
    assert!(repo.write_output(run, "new.txt", b"new").is_err());
    Ok(())
}

#[test]
fn evidence_paths_cannot_escape() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    repo.init()?;
    for id in ["", "a/b", "..", "a\\b", ".git", "/absolute"] {
        assert!(repo.output_dir(id).is_err());
    }
    for path in [
        "../escape",
        "x//x",
        "x/../report",
        ".git/config",
        "/file",
        "C:\\absolute",
    ] {
        assert!(repo.read_output("run", path).is_err());
        assert!(repo.write_output("run", path, b"log").is_err());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let dir = repo.output_dir("run")?;
        let private = repo.airstrike.join("secret");
        fs::write(&private, "private")?;
        symlink(&repo.airstrike, dir.join("link"))?;
        fs::hard_link(&private, dir.join("alias"))?;
        symlink(&repo.airstrike, repo.tests().join("runs/other"))?;
        assert!(repo.output_dir("other").is_err());
        for file in ["link/secret", "alias"] {
            assert!(repo.read_output("run", file).is_err());
            assert!(repo.write_output("run", file, b"change").is_err());
        }
        assert_eq!(fs::read(private)?, b"private");
    }
    Ok(())
}

#[test]
fn worker_snapshot_contains_only_assigned_managed_assets() -> Result<()> {
    let (tmp, repo) = workspace()?;
    seed(repo.tests())?;
    let base = repo.init()?;
    let revision = repo.commit(
        &base,
        "Writer",
        "Add test",
        &[
            Change::write("tests/run.py", "test"),
            Change::write("analysis/product.json", "{}"),
        ],
    )?;
    let dir = tmp.path().join("worker");
    repo.materialize_if(&revision, &dir, |path| {
        path == "other" || path.starts_with("tests/")
    })?;
    assert_eq!(fs::read(dir.join("tests/run.py"))?, b"test");
    assert!(!dir.join("other").exists());
    assert!(!dir.join("analysis").exists());
    assert!(!dir.join("scripts").exists());
    Ok(())
}

#[test]
fn changed_paths_compare_only_versioned_inputs_and_include_deletions() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let source = repo.source().unwrap();
    let start = seed(source)?;
    let git = checkout(source)?;
    let mut index = git.index()?;
    fs::write(source.join("scripts/start"), "edited")?;
    index.add_path(Path::new("scripts/start"))?;
    index.remove_path(Path::new("other"))?;
    let parent = git.find_commit(oid(&start)?)?;
    let sig = Signature::now("Editor", "editor@example.org")?;
    let tree = git.find_tree(index.write_tree()?)?;
    let end = git
        .commit(Some("HEAD"), &sig, &sig, "Change source", &tree, &[&parent])?
        .to_string();
    fs::write(source.join("untracked"), "excluded")?;
    assert_eq!(
        repo.source_changed(&start, &end)?,
        ["other", "scripts/start"]
    );
    let base = repo.init()?;
    let first = save(&repo, &base, "draft")?;
    let last = repo.commit(
        &first,
        "Editor",
        "Replace",
        &[Change::delete(CASE), Change::write("cases/new.json", "new")],
    )?;
    assert_eq!(repo.diff_paths(&base, &first)?, [CASE]);
    assert_eq!(repo.diff_paths(&first, &last)?, ["cases/new.json", CASE]);
    assert!(repo.diff_paths(&last, &last)?.is_empty());
    Ok(())
}

#[test]
fn worker_write_rejects_changed_inputs_but_keeps_unrelated_edits() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let newer = save(&repo, &base, "draft")?;
    let write = [Change::write("tests/run.py", "test")];
    for input in ["", "cases", "cases/", CASE] {
        let error = repo
            .commit_if(&base, "Writer", "Implement", &write, &[input.to_owned()])
            .unwrap_err();
        assert!(error.is::<Conflict>());
        assert_eq!(repo.head()?, newer);
    }
    let saved = repo.commit_if(
        &base,
        "Writer",
        "Implement",
        &write,
        &["cases/other.json".into(), "case".into()],
    )?;
    assert_eq!(repo.read(&saved, CASE)?, b"draft");
    assert_eq!(repo.read(&saved, "tests/run.py")?, b"test");
    Ok(())
}

#[test]
fn one_branch_update_publishes_each_changed_group_in_order() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let original = save(&repo, &base, "current")?;
    let groups = [
        (
            "Create suite".into(),
            vec![Change::write("suites/a.json", "suite")],
        ),
        (
            "Unchanged case".into(),
            vec![Change::write(CASE, "current")],
        ),
        (
            "Implement suite".into(),
            vec![
                Change::write("tests/test.py", "test"),
                Change::write("bindings/a.json", "binding"),
            ],
        ),
    ];
    let revision = repo.commit_groups_if(&original, "Writer", &groups, &["cases/".into()])?;
    assert_eq!(repo.head()?, revision);
    let history = repo.history("", 10)?;
    assert_eq!(history.len(), 4);
    assert_eq!(
        history[0].message,
        format!("Implement suite\n\nBase-Revision: {original}")
    );
    assert_eq!(
        history[1].message,
        format!("Create suite\n\nBase-Revision: {original}")
    );
    assert_eq!(
        repo.diff_paths(&original, &history[1].revision)?,
        ["suites/a.json"]
    );
    assert_eq!(
        repo.diff_paths(&history[1].revision, &revision)?,
        ["bindings/a.json", "tests/test.py"]
    );
    assert_eq!(
        repo.commit_groups_if(&original, "Writer", &groups, &["cases".into()])?,
        revision
    );
    assert_eq!(repo.history("", 10)?.len(), 4);
    Ok(())
}

#[test]
fn conflict_in_last_group_publishes_nothing() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let newer = save(&repo, &base, "manual")?;
    let groups = [
        (
            "Create suite".into(),
            vec![Change::write("suites/a.json", "a")],
        ),
        ("Add case".into(), vec![Change::write(CASE, "stale")]),
    ];
    let result = repo.commit_groups_if(&base, "Writer", &groups, &[]);
    assert!(result.unwrap_err().is::<Conflict>());
    assert_eq!(repo.head()?, newer);
    assert_eq!(repo.history("", 10)?.len(), 2);
    assert!(!repo.tests().join("suites/a.json").exists());
    let git = checkout(repo.tests())?;
    assert!(
        git.index()?
            .get_path(Path::new("suites/a.json"), 0)
            .is_none()
    );
    assert_eq!(fs::read(repo.tests().join(CASE))?, b"manual");
    Ok(())
}

#[test]
fn a_staged_path_in_the_output_directory_blocks_asset_writes() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let git = checkout(repo.tests())?;
    let mut index = git.index()?;
    let path = Path::new("runs/README.md");
    fs::write(repo.tests().join(path), "User document")?;
    index.add_path(path)?;
    index.write()?;
    assert!(save(&repo, &base, "draft").is_err());
    assert!(repo.output_dir("next").is_err());
    assert_eq!(repo.head()?, base);
    assert!(!repo.tests().join(CASE).exists());
    assert!(checkout(repo.tests())?.index()?.get_path(path, 0).is_some());
    Ok(())
}

#[test]
fn evidence_retries_compare_the_entire_file_and_display_reads_are_bounded() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    repo.init()?;
    let mut data = vec![5_u8; 16385];
    repo.write_output("run", "sample.bin", &data)?;
    repo.write_output("run", "sample.bin", &data)?;
    data[16384] = 6;
    assert!(repo.write_output("run", "sample.bin", &data).is_err());
    let path = repo.output_dir("run")?.join("oversize.bin");
    fs::File::create_new(path)?.set_len(64 * 1024 * 1024 + 1)?;
    assert!(repo.read_output("run", "oversize.bin").is_err());
    Ok(())
}

#[test]
fn batch_history_counts_deletion_and_stops_at_the_requested_revision() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let root = seed(repo.tests())?;
    let init = repo.init()?;
    let draft = save(&repo, &init, "draft")?;
    let deleted = repo.commit(&draft, "Editor", "Retire", &[Change::delete(CASE)])?;
    let paths = [
        "scripts/start".into(),
        CASE.into(),
        CASE.into(),
        "cases/missing.json".into(),
    ];
    let current = repo.last_changed(&deleted, &paths)?;
    assert_eq!(current.len(), 2);
    assert_eq!(current[CASE], (0, deleted));
    assert_eq!(current["scripts/start"], (3, root.clone()));
    let earlier = repo.last_changed(&draft, &paths)?;
    assert_eq!(earlier[CASE], (0, draft));
    assert_eq!(earlier["scripts/start"], (2, root));
    assert!(repo.last_changed(&init, &[])?.is_empty());
    assert!(repo.last_changed(&init, &["runs/raw".into()]).is_err());
    Ok(())
}

#[test]
fn batch_history_ranks_merge_changes_against_the_first_parent_only() -> Result<()> {
    let (_tmp, repo) = workspace()?;
    let base = repo.init()?;
    let case = save(&repo, &base, "case")?;
    let binding = "bindings/test.json";
    let bound = repo.commit(&case, "Writer", "Bind", &[Change::write(binding, "test")])?;
    let git = checkout(repo.tests())?;
    let sig = Signature::now("Writer", "writer@example.org")?;
    let left = git.find_commit(oid(&bound)?)?;
    let shared = git.find_commit(oid(&case)?)?;
    let add_readme = |tree: &git2::Tree| -> Result<_> {
        let mut builder = git.treebuilder(Some(tree))?;
        builder.insert("README.md", git.blob(b"help")?, 0o100644)?;
        Ok(git.find_tree(builder.write()?)?)
    };
    let side = git.commit(
        None,
        &sig,
        &sig,
        "Document",
        &add_readme(&shared.tree()?)?,
        &[&shared],
    )?;
    let merge = git
        .commit(
            None,
            &sig,
            &sig,
            "Merge",
            &add_readme(&left.tree()?)?,
            &[&left, &git.find_commit(side)?],
        )?
        .to_string();
    let history = repo.last_changed(&merge, &[CASE.into(), binding.into(), "README.md".into()])?;
    assert_eq!(history[CASE], (2, case));
    assert_eq!(history[binding], (1, bound));
    assert_eq!(history["README.md"], (0, merge));
    Ok(())
}
