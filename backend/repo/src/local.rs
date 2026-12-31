//! Worktree and metadata files. Inputs are normalized relative paths.
use super::*;
use std::io::{ErrorKind, Write};
use tempfile::NamedTempFile;

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn folder(root: &Path, path: &Path, create: bool) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for name in path {
        dir.push(name);
        if create
            && let Err(e) = fs::create_dir(&dir)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        if let Some(info) = metadata(&dir)? {
            ensure!(info.is_dir(), "expected a directory without links");
            ensure!(metadata(&dir.join(".git"))?.is_none(), "nested checkout");
        }
    }
    Ok(dir)
}

pub(super) fn file(root: &Path, path: &str) -> Result<Option<PathBuf>> {
    let name = Path::new(path);
    let parent = folder(root, name.parent().context("missing parent")?, false)?;
    let dest = parent.join(name.file_name().context("missing filename")?);
    let Some(meta) = metadata(&dest)? else {
        return Ok(None);
    };
    ensure!(meta.is_file(), "expected a regular file without links");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.nlink() == 1, "hard linked files are not allowed");
    }
    Ok(Some(dest))
}

pub(super) fn temporary(root: &Path, path: &str, bytes: &[u8]) -> Result<NamedTempFile> {
    let parent = Path::new(path).parent().context("missing parent")?;
    let mut temp = NamedTempFile::new_in(folder(root, parent, true)?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}
