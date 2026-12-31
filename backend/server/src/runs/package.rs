//! A trusted, pre-built package can accompany the source checkout. Pin its
//! contents before dispatch and never give the worker the live installation.

use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

/// Include names, directory structure and executable bits in the build identity.
pub(super) fn fingerprint(root: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    walk(root, None, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// Copy into a fresh private directory. Hash the copy, not the mutable input.
pub(super) fn snapshot(root: &Path, destination: &Path, expected: &str) -> Result<()> {
    ensure!(
        !destination.starts_with(root),
        "Package overlaps run scratch space."
    );
    let mut hash = Sha256::new();
    walk(root, Some(destination), &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "The selected package changed. Start a new run."
    );
    Ok(())
}

fn walk(root: &Path, destination: Option<&Path>, hash: &mut Sha256) -> Result<()> {
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "Expected a package directory without links."
    );
    if let Some(dir) = destination {
        fs::create_dir(dir)?;
    }
    let mut entries = root.read_dir()?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    hash.update((entries.len() as u64).to_be_bytes());
    for entry in entries {
        let name = entry.file_name();
        ensure!(
            !name.as_encoded_bytes().starts_with(b".")
                && !airstrike_discovery::credential_path(&name.to_string_lossy()),
            "Keep credentials, hidden files and repository metadata outside the package."
        );
        let kind = entry.file_type()?;
        let source = entry.path();
        let target = destination.map(|dir| dir.join(&name));
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_encoded_bytes());
        hash.update([u8::from(kind.is_dir())]);
        if kind.is_dir() {
            walk(&source, target.as_deref(), hash)?;
        } else {
            ensure!(
                kind.is_file() && entry.metadata()?.nlink() == 1,
                "The package must contain only ordinary files and directories."
            );
            let file = if let Some(to) = target {
                fs::copy(source, &to)?;
                to
            } else {
                source
            };
            let mut contents = fs::File::open(file)?;
            let meta = contents.metadata()?;
            hash.update([u8::from(meta.permissions().mode() & 0o111 != 0)]);
            hash.update(meta.len().to_be_bytes());
            ensure!(
                io::copy(&mut contents, hash)? == meta.len(),
                "Package size changed while reading it."
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn unchanged_package_is_frozen_and_changed_builds_cannot_be_retried() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let package = dir.path().join("package");
        fs::create_dir_all(package.join("bin"))?;
        let executable = package.join("bin/app");
        fs::write(&executable, "first")?;
        let before = fingerprint(&package)?;
        let frozen = dir.path().join("frozen");
        snapshot(&package, &frozen, &before)?;
        assert_eq!(fingerprint(&frozen)?, before);
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;
        assert_ne!(fingerprint(&package)?, before);
        fs::write(&executable, "other")?;
        assert!(snapshot(&package, &dir.path().join("retry"), &before).is_err());
        assert_eq!(fs::read_to_string(frozen.join("bin/app"))?, "first");
        Ok(())
    }

    #[test]
    fn links_and_repository_metadata_do_not_enter_a_worker() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let package = dir.path().join("build");
        fs::create_dir(&package)?;
        symlink(dir.path(), package.join("link"))?;
        assert!(fingerprint(&package).is_err());
        fs::remove_file(package.join("link"))?;
        fs::write(dir.path().join("data"), "outside")?;
        fs::hard_link(dir.path().join("data"), package.join("link"))?;
        assert!(fingerprint(&package).is_err());
        fs::remove_file(package.join("link"))?;
        fs::write(package.join("credentials.json"), "private")?;
        assert!(fingerprint(&package).is_err());
        fs::remove_file(package.join("credentials.json"))?;
        fs::create_dir(package.join(".git"))?;
        assert!(fingerprint(&package).is_err());
        Ok(())
    }
}
