//! Codex owns credential contents and rotation. Inspect only filesystem metadata.
use super::Error;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::fs;

async fn check_file(path: &Path, _credential: bool) -> Result<bool, Error> {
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
        let forbidden = if _credential { 0o077 } else { 0o022 };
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

#[cfg(not(unix))]
pub(super) async fn shared(_: &Path, _: &Path) -> Result<PathBuf, Error> {
    Err(Error::Configuration)
}

/// Codex atomically replaces its credential on refresh. Refer to the exact
/// authorized file and rotation locks, never to a copy or the whole home.
#[cfg(unix)]
pub(super) async fn shared(source: &Path, codex: &Path) -> Result<PathBuf, Error> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(source)
        .await
        .map_err(|_| Error::Configuration)?;
    if !source.is_absolute()
        || !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
        || source.starts_with(codex)
        || codex.starts_with(source)
        || fs::canonicalize(source)
            .await
            .map_err(|_| Error::Configuration)?
            != source
    {
        return Err(Error::Configuration);
    }
    let auth = source.join("auth.json");
    if !check_file(&auth, true).await? {
        return Err(Error::Authentication);
    }
    for name in ["auth.lock", "auth.json.lock"] {
        check_file(&source.join(name), false).await?;
    }
    // Validate all preexisting entries before adding any link. Concurrent
    // discovery and turns can race to install the same link on first use.
    let mut missing = Vec::new();
    for name in ["auth.lock", "auth.json.lock", "auth.json"] {
        let link = codex.join(name);
        let expected = source.join(name);
        match fs::read_link(&link).await {
            Ok(actual) if actual == expected => {}
            Err(e) if e.kind() == ErrorKind::NotFound => missing.push((link, expected)),
            _ => return Err(Error::Configuration),
        }
    }
    for (link, expected) in missing {
        match fs::symlink(&expected, &link).await {
            Ok(()) => {}
            Err(e)
                if e.kind() == ErrorKind::AlreadyExists
                    && fs::read_link(link)
                        .await
                        .is_ok_and(|actual| actual == expected) => {}
            Err(_) => return Err(Error::Configuration),
        }
    }
    Ok(auth)
}
