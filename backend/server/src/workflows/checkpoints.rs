//! Incomplete agent proposals belong to one workflow. They outlive the worker's
//! temporary directory but cannot enter a product snapshot or a test workspace.
use super::state::Kind;
use crate::App;
use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn path(app: &App, workflow: Uuid, stage: Kind) -> PathBuf {
    app.scratch_root()
        .join(format!("replies-{workflow}-{}", stage.name()))
}

fn private(path: &Path, session: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != session.metadata()?.uid() || meta.mode() & 0o077 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

pub(super) fn open(app: &App, workflow: Uuid, stage: Kind) -> Option<PathBuf> {
    let path = path(app, workflow, stage);
    let result = match fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => private(&path, &app.scratch),
        other => other,
    };
    if let Err(error) = result {
        tracing::warn!(%workflow, %error, "Reply recovery is unavailable for this assignment");
        return None;
    }
    Some(path)
}

pub(super) fn clear(app: &App, workflow: Uuid, stage: Kind) {
    let path = path(app, workflow, stage);
    if let Err(error) = private(&path, &app.scratch).and_then(|_| fs::remove_dir_all(path))
        && error.kind() != ErrorKind::NotFound
    {
        tracing::warn!(%workflow, %error, "Could not clear the stage's temporary replies");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn checkpoints_refuse_links_and_shared_directories() -> io::Result<()> {
        let owner = tempfile::tempdir()?;
        let private_dir = owner.path().join("replies");
        fs::DirBuilder::new().mode(0o700).create(&private_dir)?;
        private(&private_dir, owner.path())?;
        let link = owner.path().join("link");
        symlink(&private_dir, &link)?;
        assert!(private(&link, owner.path()).is_err());
        fs::set_permissions(&private_dir, fs::Permissions::from_mode(0o755))?;
        assert!(private(&private_dir, owner.path()).is_err());
        Ok(())
    }
}
