use super::*;
use git2::{Commit, DiffOptions, FileMode, ObjectType, Tree, TreeWalkMode, TreeWalkResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

/// A test repository change. Time is seconds since the Unix epoch.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revision {
    pub revision: String,
    pub author: String,
    pub message: String,
    pub timestamp: i64,
}

impl Repo {
    /// Return an asset from the named commit, independent of working tree changes.
    pub fn read(&self, revision: &str, path: &str) -> Result<Vec<u8>> {
        ensure!(asset(path), "invalid test asset path");
        read(&checkout(&self.tests)?, revision, path)
    }

    pub fn read_source(&self, revision: &str, path: &str) -> Result<Vec<u8>> {
        ensure!(relative(path), "invalid source path");
        read(&self.source_git()?, revision, path)
    }

    /// List versioned assets below a directory. Use an empty prefix for all assets.
    pub fn list(&self, revision: &str, prefix: &str) -> Result<Vec<String>> {
        list(&checkout(&self.tests)?, revision, prefix, asset)
    }

    pub fn list_source(&self, revision: &str, prefix: &str) -> Result<Vec<String>> {
        list(&self.source_git()?, revision, prefix, relative)
    }

    /// Managed test assets added, removed or changed between commits.
    pub fn diff_paths(&self, base: &str, head: &str) -> Result<Vec<String>> {
        changes(&checkout(&self.tests)?, base, head, asset)
    }

    /// Regular product files added, removed or changed between commits.
    /// Apply project scope before sharing paths with agents or workers.
    pub fn source_changed(&self, base: &str, head: &str) -> Result<Vec<String>> {
        changes(&self.source_git()?, base, head, relative)
    }

    /// Copy managed test assets into an empty disposable directory. Never copy
    /// Git metadata, links, nested repositories, run outputs or unrelated files.
    pub fn materialize(&self, revision: &str, destination: &Path) -> Result<()> {
        self.export(&checkout(&self.tests)?, revision, destination, asset)
    }

    /// Give a worker only the assigned subset of managed test assets.
    pub fn materialize_if(
        &self,
        revision: &str,
        destination: &Path,
        allowed: impl Fn(&str) -> bool,
    ) -> Result<()> {
        self.export(&checkout(&self.tests)?, revision, destination, |path| {
            asset(path) && allowed(path)
        })
    }

    /// Export regular source files only. Never execute product checkout hooks.
    pub fn materialize_source(&self, revision: &str, destination: &Path) -> Result<()> {
        self.export(&self.source_git()?, revision, destination, relative)
    }

    /// Apply the product's source scope before copying any bytes to a worker.
    pub fn materialize_source_if(
        &self,
        revision: &str,
        destination: &Path,
        allowed: impl Fn(&str) -> bool,
    ) -> Result<()> {
        self.export(&self.source_git()?, revision, destination, |path| {
            relative(path) && allowed(path)
        })
    }

    fn export(
        &self,
        git: &Repository,
        revision: &str,
        dest: &Path,
        allowed: impl Fn(&str) -> bool,
    ) -> Result<()> {
        let dest = destination(dest)?;
        separate(&dest, &self.airstrike)?;
        separate(&dest, &self.tests)?;
        if let Some(root) = self.source() {
            separate(&dest, root)?;
        }
        if dest.exists() {
            ensure!(
                dest.read_dir()?.next().is_none(),
                "destination must be empty"
            );
        } else {
            fs::create_dir(&dest)?;
        }
        for (path, id, _mode) in files(git, revision, "", allowed)? {
            let file = dest.join(path);
            fs::create_dir_all(file.parent().unwrap())?;
            let mut out = fs::File::create_new(file)?;
            out.write_all(git.find_blob(id)?.content())?;
            #[cfg(unix)]
            if _mode == 0o100755 {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    }

    /// Newest changes first. Pass an empty path for all changes.
    pub fn history(&self, path: &str, limit: usize) -> Result<Vec<Revision>> {
        self.history_at(&self.head()?, path, limit)
    }

    /// Find each asset's latest change in one first-parent walk. Distance zero
    /// is the supplied revision. Deletions count. Untouched paths are absent.
    pub fn last_changed(
        &self,
        revision: &str,
        paths: &[String],
    ) -> Result<BTreeMap<String, (usize, String)>> {
        let mut found = BTreeMap::new();
        self.visit_changes(revision, paths, |path, distance, revision| {
            found.insert(path.to_owned(), (distance, revision.to_owned()));
            false
        })?;
        Ok(found)
    }

    /// Visit first-parent changes newest first, starting at the given revision.
    /// Return true to follow a path further, up to its most recent creation.
    pub fn visit_changes(
        &self,
        revision: &str,
        paths: &[String],
        mut visit: impl FnMut(&str, usize, &str) -> bool,
    ) -> Result<()> {
        ensure!(
            paths.iter().all(|path| asset(path)),
            "invalid test asset path"
        );
        let mut pending: BTreeSet<_> = paths.iter().map(String::as_str).collect();
        let git = checkout(&self.tests)?;
        let mut commit = git.find_commit(oid(revision)?)?;
        let mut distance = 0;
        while !pending.is_empty() {
            let parent = (commit.parent_count() > 0)
                .then(|| commit.parent(0))
                .transpose()?;
            let before = parent.as_ref().map(Commit::tree).transpose()?;
            for path in changed_paths(&git, before.as_ref(), &commit.tree()?, |p| {
                pending.contains(p)
            })? {
                if visit(&path, distance, &commit.id().to_string())
                    && let Some(tree) = &before
                    && matches!(entry(tree, &path)?, Some((_, 0o100644 | 0o100755)))
                {
                    continue;
                }
                pending.remove(path.as_str());
            }
            let Some(first) = parent else {
                break;
            };
            commit = first;
            distance += 1;
        }
        Ok(())
    }

    /// Follow the history of a frozen test revision, even if HEAD has moved.
    pub fn history_at(&self, revision: &str, path: &str, limit: usize) -> Result<Vec<Revision>> {
        ensure!(path.is_empty() || asset(path), "invalid asset path");
        let git = checkout(&self.tests)?;
        let mut log = git.revwalk()?;
        log.push(oid(revision)?)?;
        let mut revisions = Vec::new();
        for id in log {
            if revisions.len() == limit {
                break;
            }
            let commit = git.find_commit(id?)?;
            if path.is_empty() || touches(&commit, path)? {
                revisions.push(Revision {
                    revision: commit.id().to_string(),
                    author: commit.author().name().unwrap_or_default().to_owned(),
                    message: commit.message().unwrap_or_default().to_owned(),
                    timestamp: commit.time().seconds(),
                });
            }
        }
        Ok(revisions)
    }
}

fn changes(
    git: &Repository,
    base: &str,
    head: &str,
    allowed: fn(&str) -> bool,
) -> Result<Vec<String>> {
    let before = git.find_commit(oid(base)?)?.tree()?;
    let after = git.find_commit(oid(head)?)?.tree()?;
    changed_paths(git, Some(&before), &after, allowed)
}

pub(super) fn changed_paths(
    git: &Repository,
    before: Option<&Tree>,
    after: &Tree,
    allowed: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let mut options = DiffOptions::new();
    options.skip_binary_check(true);
    let diff = git.diff_tree_to_tree(before, Some(after), Some(&mut options))?;
    let mut paths = BTreeSet::new();
    for delta in diff.deltas() {
        for file in [delta.old_file(), delta.new_file()] {
            if matches!(file.mode(), FileMode::Blob | FileMode::BlobExecutable)
                && let Some(path) = file.path().and_then(Path::to_str)
                && allowed(path)
            {
                paths.insert(path.to_owned());
            }
        }
    }
    Ok(paths.into_iter().collect())
}

fn touches(commit: &Commit, path: &str) -> Result<bool> {
    let current = entry(&commit.tree()?, path)?;
    if commit.parent_count() == 0 {
        return Ok(current.is_some());
    }
    Ok(current != entry(&commit.parent(0)?.tree()?, path)?)
}

pub(super) fn entry(tree: &Tree, path: &str) -> Result<Option<(Oid, i32)>> {
    match tree.get_path(Path::new(path)) {
        Ok(entry) => Ok(Some((entry.id(), entry.filemode()))),
        Err(e) if e.code() == ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn read(git: &Repository, revision: &str, path: &str) -> Result<Vec<u8>> {
    let tree = git.find_commit(oid(revision)?)?.tree()?;
    let (id, mode) = entry(&tree, path)?.context("file missing at this revision")?;
    ensure!(
        matches!(mode, 0o100644 | 0o100755),
        "expected a regular file"
    );
    Ok(git.find_blob(id)?.content().to_owned())
}

fn list(
    git: &Repository,
    revision: &str,
    prefix: &str,
    allowed: fn(&str) -> bool,
) -> Result<Vec<String>> {
    Ok(files(git, revision, prefix, allowed)?
        .into_iter()
        .map(|(path, _, _)| path)
        .collect())
}

fn files(
    git: &Repository,
    revision: &str,
    prefix: &str,
    allowed: impl Fn(&str) -> bool,
) -> Result<Vec<(String, Oid, i32)>> {
    ensure!(prefix != "/", "invalid prefix");
    let prefix = prefix.strip_suffix('/').unwrap_or(prefix);
    ensure!(prefix.is_empty() || relative(prefix), "invalid prefix");
    let tree = git.find_commit(oid(revision)?)?.tree()?;
    let mut paths = Vec::new();
    tree.walk(TreeWalkMode::PreOrder, |base, entry| {
        if entry.name().is_none() {
            return TreeWalkResult::Skip;
        }
        if entry.kind() == Some(ObjectType::Blob)
            && matches!(entry.filemode(), 0o100644 | 0o100755)
            && let Some(name) = entry.name()
        {
            let path = format!("{base}{name}");
            if allowed(&path) && Path::new(&path).starts_with(prefix) {
                paths.push((path, entry.id(), entry.filemode()));
            }
        }
        TreeWalkResult::Ok
    })?;
    paths.sort_unstable();
    Ok(paths)
}
