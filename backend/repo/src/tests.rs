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
    let copy = tmp.path().join("source-copy");
    repo.materialize_source(&input, &copy)?;
    assert_eq!(fs::read(copy.join("scripts/start"))?, b"original");
    Ok(())
}
