//! Codex owns credential contents and rotation. Inspect only filesystem metadata.
use super::Error;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::fs;

async fn check_file(path: &Path, credential: bool) -> Result<bool, Error> {
    let meta = match fs::symlink_metadata(path).await {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(Error::Configuration),
    };
    if !meta.is_file() {
        return Err(Error::Configuration);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Legacy Codex lock files can be readable. Only the owner may write.
        let forbidden = if credential { 0o077 } else { 0o022 };
        if meta.uid() != rustix::process::geteuid().as_raw()
            || meta.nlink() != 1
            || meta.mode() & forbidden != 0
        {
            return Err(Error::Configuration);
        }
    }
    Ok(true)
}

pub(super) async fn isolated(codex: &Path) -> Result<PathBuf, Error> {
    let auth = codex.join("auth.json");
    check_file(&auth, true).await?;
    for name in ["auth.lock", "auth.json.lock"] {
        check_file(&codex.join(name), false).await?;
    }
    Ok(auth)
}
