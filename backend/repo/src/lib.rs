//! Read immutable product inputs and manage a separate Git checkout for test assets.
//! Repositories are local. No shell, checkout filters, hooks or remote operations.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use git2::{ErrorCode, Oid, Repository};

mod edit;
mod local;
mod output;
pub use edit::{Change, Conflict};
mod snapshot;
pub use snapshot::Revision;

/// Validated roots. Each operation gets a fresh Git handle and observes current refs.
#[derive(Clone, Debug)]
pub struct Repo {
    airstrike: PathBuf,
    source: Option<PathBuf>,
    tests: PathBuf,
}

impl Repo {
    /// Validate the three ownership boundaries without creating files.
    /// A source directory can contain unversioned inputs. Tests may be a new directory.
    pub fn open(airstrike: &Path, source: Option<&Path>, tests: &Path) -> Result<Self> {
        let airstrike = directory(airstrike)?;
        let source = source.map(directory).transpose()?;
        let tests = destination(tests)?;
        separate(&airstrike, &tests)?;
        if let Some(root) = &source {
            separate(root, &airstrike)?;
            separate(root, &tests)?;
            if has_git_dir(root)? {
                checkout(root)?;
            }
        }
        if has_git_dir(&tests)? {
            checkout(&tests)?;
        }
        Ok(Self {
            airstrike,
            source,
            tests,
        })
    }

    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    pub fn tests(&self) -> &Path {
        &self.tests
    }

    pub fn head(&self) -> Result<String> {
        Ok(checkout(&self.tests)?
            .head()?
            .peel_to_commit()?
            .id()
            .to_string())
    }

    /// A deployment or unversioned source has no Git revision.
    pub fn source_head(&self) -> Result<Option<String>> {
        if let Some(path) = self.source()
            && has_git_dir(path)?
        {
            return Ok(head(&checkout(path)?)?.map(|oid| oid.to_string()));
        }
        Ok(None)
    }

    fn source_git(&self) -> Result<Repository> {
        checkout(self.source().context("no source checkout")?)
    }
}

fn directory(path: &Path) -> Result<PathBuf> {
    let root = path.canonicalize().context("cannot resolve directory")?;
    ensure!(root.is_dir(), "expected a directory");
    ensure!(
        !root.iter().any(|p| p.eq_ignore_ascii_case(".git")),
        "Git metadata is private"
    );
    Ok(root)
}

fn destination(path: &Path) -> Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(info) => {
            ensure!(info.is_dir(), "expected a directory, no links");
            directory(path)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let name = path.file_name().context("invalid directory name")?;
            ensure!(
                !name.eq_ignore_ascii_case(".git"),
                "Git metadata is private"
            );
            let parent = path.parent().context("directory needs a parent")?;
            Ok(directory(if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            })?
            .join(name))
        }
        Err(e) => Err(e.into()),
    }
}

fn separate(a: &Path, b: &Path) -> Result<()> {
    ensure!(
        !a.starts_with(b) && !b.starts_with(a),
        "workspace directories overlap"
    );
    Ok(())
}

fn has_git_dir(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path.join(".git")) {
        Ok(info) => {
            ensure!(info.is_dir(), "linked Git directories are not allowed");
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Never search parent repositories. Refuse linked metadata and shared object stores.
fn checkout(root: &Path) -> Result<Repository> {
    ensure!(
        directory(root)? == root && has_git_dir(root)?,
        "expected an independent checkout"
    );
    let metadata = root.join(".git");
    for name in [
        "HEAD",
        "config",
        "refs",
        "packed-refs",
        "index",
        "objects",
        "objects/info",
        "objects/pack",
        "logs",
    ] {
        if let Ok(info) = fs::symlink_metadata(metadata.join(name)) {
            ensure!(!info.is_symlink(), "linked Git metadata");
        }
    }
    for name in [
        "commondir",
        "objects/info/alternates",
        "objects/info/http-alternates",
    ] {
        ensure!(
            fs::symlink_metadata(metadata.join(name))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            "shared Git metadata"
        );
    }
    let repo = Repository::open(root)?;
    ensure!(
        repo.workdir() == Some(root) && repo.path() == metadata && repo.commondir() == metadata,
        "checkout redirects outside its repository"
    );
    Ok(repo)
}

fn head(git: &Repository) -> Result<Option<Oid>> {
    match git.head() {
        Ok(reference) => Ok(Some(reference.peel_to_commit()?.id())),
        Err(e) if e.code() == ErrorCode::UnbornBranch => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn oid(revision: &str) -> Result<Oid> {
    ensure!(revision.len() == 40, "expected a full Git revision");
    Ok(Oid::from_str(revision)?)
}

fn relative(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git"))
}

const DIRS: &[&str] = &[
    "analysis",
    "inventories",
    "scope",
    "suites",
    "cases",
    "procedures",
    "fixtures",
    "tests",
    "bindings",
    "profiles",
    "templates",
    "scripts",
    "docs",
];
fn asset(path: &str) -> bool {
    path == "README.md"
        || (relative(path)
            && path
                .split_once('/')
                .is_some_and(|(top, _)| DIRS.contains(&top))
            && !path.split('/').any(|part| part.starts_with('.'))
            && !path.to_ascii_lowercase().ends_with(".log"))
}

#[cfg(test)]
mod tests;
