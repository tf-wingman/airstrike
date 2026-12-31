use super::*;
use anyhow::bail;
use git2::{
    Index, IndexEntry, IndexTime, ObjectType, RepositoryInitOptions, RepositoryState, Signature,
};
use std::collections::BTreeSet;
use tempfile::TempPath;

const IGNORE: &str = ".gitignore";

/// One complete asset replacement or removal in an atomic change.
#[derive(Debug, Clone)]
pub struct Change {
    path: String,
    bytes: Option<Vec<u8>>,
}

impl Change {
    pub fn write(path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            bytes: Some(bytes.into()),
        }
    }

    pub fn delete(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            bytes: None,
        }
    }
}

/// Reload this asset before editing. Other work remains intact.
#[derive(Debug)]
pub struct Conflict;

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("asset changed or has local edits")
    }
}

impl std::error::Error for Conflict {}

impl Repo {
    /// Register an independent test checkout. A new repository must start empty.
    /// Record the shared output exclusion without staging other work.
    pub fn init(&self) -> Result<String> {
        ensure!(destination(&self.tests)? == self.tests, "test path changed");
        if !self.tests.exists() {
            fs::create_dir(&self.tests)?;
        }
        let _writer = self.lock()?;
        if !has_git_dir(&self.tests)? {
            ensure!(
                self.tests.read_dir()?.next().is_none(),
                "initialize Git first for a nonempty test directory"
            );
            Repository::init_opts(
                &self.tests,
                RepositoryInitOptions::new()
                    .initial_head("main")
                    .external_template(false)
                    .no_reinit(true),
            )?;
        }
        let git = checkout(&self.tests)?;
        let base = head(&git)?;
        no_tracked_runs(&git)?;
        for name in DIRS.iter().copied().chain(["runs"]) {
            local::folder(&self.tests, Path::new(name), true)?;
        }
        let mut ignore = match local::file(&self.tests, IGNORE)? {
            Some(path) => fs::read(path)?,
            None => Vec::new(),
        };
        if !ignore.split(|b| *b == b'\n').any(|line| line == b"/runs/")
            || !git.is_path_ignored("runs/check")?
        {
            if !ignore.is_empty() && !ignore.ends_with(b"\n") {
                ignore.push(b'\n');
            }
            ignore.extend_from_slice(b"/runs/\n");
        }
        save(
            &git,
            base,
            "AirStrike",
            "Keep local run output outside version control",
            &[Change::write(IGNORE, ignore)],
        )
    }

    /// Save only the requested paths. Unrelated edits since base are kept.
    /// The caller enforces the actor's assignment and validates the asset content.
    pub fn commit(
        &self,
        base: &str,
        author: &str,
        reason: &str,
        changes: &[Change],
    ) -> Result<String> {
        ensure!(!changes.is_empty(), "no changes supplied");
        let mut paths = BTreeSet::new();
        for change in changes {
            ensure!(asset(&change.path), "invalid test asset path");
            ensure!(
                paths.insert(Path::new(&change.path)),
                "duplicate asset path"
            );
        }
        for path in &paths {
            ensure!(
                !path.ancestors().skip(1).any(|p| paths.contains(p)),
                "overlapping asset paths"
            );
        }
        let _writer = self.lock()?;
        let git = checkout(&self.tests)?;
        no_tracked_runs(&git)?;
        save(&git, Some(oid(base)?), author, reason, changes)
    }

    fn lock(&self) -> Result<fs::File> {
        let handle = fs::File::open(&self.tests)?;
        handle.lock()?;
        Ok(handle)
    }
}

pub(super) fn no_tracked_runs(git: &Repository) -> Result<()> {
    if let Some(id) = head(git)? {
        ensure!(
            git.find_commit(id)?.tree()?.get_name("runs").is_none(),
            "run output must be untracked"
        );
    }
    ensure!(
        !git.index()?
            .iter()
            .any(|e| e.path == b"runs" || e.path.starts_with(b"runs/")),
        "run output must be unstaged"
    );
    Ok(())
}

// Git's normal index lock prevents an editor from losing a concurrent staged change.
// Prepare an independent commit tree from HEAD and mirror only our edits to the index.
fn locked_index(git: &Repository) -> Result<(Index, TempPath)> {
    let index = git.path().join("index");
    if !index.exists() {
        git.index()?.write()?;
    }
    let path = git.path().join("index.lock");
    let mut file = fs::File::create_new(&path).context("test index is busy")?;
    let lock = TempPath::try_from_path(path)?;
    std::io::copy(&mut fs::File::open(index)?, &mut file)?;
    let staged = Index::open(&lock)?;
    ensure!(
        !staged.has_conflicts(),
        "test repository has unresolved conflicts"
    );
    Ok((staged, lock))
}

fn save(
    git: &Repository,
    base: Option<Oid>,
    author: &str,
    reason: &str,
    changes: &[Change],
) -> Result<String> {
    let root = git.workdir().context("no test checkout")?;
    ensure!(
        git.state() == RepositoryState::Clean,
        "test checkout has an unfinished Git operation"
    );
    ensure!(
        !author.trim().is_empty()
            && !author.contains(['<', '>'])
            && !author.chars().any(char::is_control),
        "invalid author"
    );
    ensure!(
        !reason.trim().is_empty() && !reason.contains('\0'),
        "missing or invalid change reason"
    );
    let signature = Signature::now(author, "author@airstrike.local")?;
    let mut transaction = git.transaction()?;
    transaction.lock_ref("HEAD")?;
    let reference = git.find_reference("HEAD")?;
    let branch = reference
        .symbolic_target()
        .context("select a test branch first")?;
    ensure!(
        branch.starts_with("refs/heads/") && relative(branch),
        "expected a local branch"
    );
    for path in [
        branch.to_owned(),
        format!("logs/{branch}"),
        "logs/HEAD".to_owned(),
    ] {
        local::file(git.path(), &path)?;
    }
    for dir in git.path().join("objects").read_dir()? {
        ensure!(!dir?.file_type()?.is_symlink(), "linked object directory");
    }
    transaction.lock_ref(branch)?;
    let current = head(git)?;
    if current != base {
        let (Some(h), Some(b)) = (current, base) else {
            bail!(Conflict)
        };
        if !git.graph_descendant_of(h, b).context(Conflict)? {
            bail!(Conflict);
        }
    }
    let parent = current.map(|id| git.find_commit(id)).transpose()?;
    let tip = parent.as_ref().map(|c| c.tree()).transpose()?;
    let original = base.map(|id| git.find_commit(id)?.tree()).transpose()?;
    let (mut staged, lock) = locked_index(git)?;
    let mut tree = Index::new()?;
    if let Some(tip) = &tip {
        tree.read_tree(tip)?;
    }
    let mut pending = Vec::new();
    for edit in changes {
        let path = &edit.path;
        let name = Path::new(path);
        let old = tree.get_path(name, 0);
        let last = old.as_ref().map(|e| (e.id, e.mode as i32));
        ensure!(
            last.is_none_or(|(_, mode)| matches!(mode, 0o100644 | 0o100755)),
            "expected a regular file"
        );
        let before = original
            .as_ref()
            .map(|t| snapshot::entry(t, path))
            .transpose()?
            .flatten();
        let data = edit.bytes.as_deref();
        let desired = data
            .map(|b| Oid::hash_object(ObjectType::Blob, b))
            .transpose()?;
        let on_disk = local::file(root, path)?;
        let disk_id = on_disk
            .as_ref()
            .map(|p| Oid::hash_file(ObjectType::Blob, p))
            .transpose()?;
        if staged.get_path(name, 0).map(|e| (e.id, e.mode as i32)) != last
            || disk_id != last.map(|e| e.0)
        {
            return Err(Conflict).context(format!("local edit in {path}"));
        }
        if desired == disk_id {
            continue;
        }
        if last != before {
            return Err(Conflict).context(format!("stale edit to {path}"));
        }
        if old.is_none() {
            ensure!(!git.is_path_ignored(name)?, "cannot save an ignored asset");
            // An index add can silently remove parent or child entries.
            // Check both the staged state and HEAD before changing the file type.
            for index in [&tree, &staged] {
                if name
                    .ancestors()
                    .skip(1)
                    .any(|p| !p.as_os_str().is_empty() && index.get_path(p, 0).is_some())
                    || index.find_prefix(format!("{path}/")).is_ok()
                {
                    bail!(Conflict);
                }
            }
        }
        let previous = old.map(|e| e.mode);
        if let Some(bytes) = data {
            let entry = record(path, git.blob(bytes)?, previous.unwrap_or(0o100644));
            tree.add(&entry)?;
            staged.add(&entry)?;
        } else {
            tree.remove_path(name)?;
            staged.remove_path(name)?;
        }
        pending.push((edit, on_disk.map(fs::read).transpose()?));
    }
    if pending.is_empty() {
        return Ok(current.context("empty initial commit")?.to_string());
    }
    staged.write()?;
    let tree = git.find_tree(tree.write_tree_to(git)?)?;
    let message = match base {
        Some(id) => format!("{}\n\nBase-Revision: {id}", reason.trim()),
        None => reason.to_owned(),
    };
    let revision = git.commit(
        None,
        &signature,
        &signature,
        &message,
        &tree,
        &parent.iter().collect::<Vec<_>>(),
    )?;
    transaction.set_target(branch, revision, Some(&signature), reason)?;
    let mut applied = 0;
    let update = (|| -> Result<()> {
        for (edit, _) in &pending {
            replace(root, &edit.path, edit.bytes.as_deref())?;
            applied += 1;
        }
        transaction.commit()?;
        Ok(())
    })();
    if let Err(error) = update {
        for (edit, previous) in pending[..applied].iter().rev() {
            replace(root, &edit.path, previous.as_deref())
                .context("restore checkout after failed commit")?;
        }
        return Err(error);
    }
    lock.persist(git.path().join("index"))?;
    Ok(revision.to_string())
}

fn replace(root: &Path, name: &str, data: Option<&[u8]>) -> Result<()> {
    let existing = local::file(root, name)?;
    if let Some(bytes) = data {
        let temp = local::temporary(root, name, bytes)?;
        if let Some(path) = existing {
            temp.as_file()
                .set_permissions(path.metadata()?.permissions())?;
            temp.persist(path)?;
        } else {
            temp.persist_noclobber(root.join(name))?;
        }
    } else if let Some(path) = existing {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn record(path: &str, id: Oid, mode: u32) -> IndexEntry {
    IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}
