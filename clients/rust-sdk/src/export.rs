use std::{
    io::{self, Write},
    path::Path,
};
use tempfile::NamedTempFile;

/// Save a complete report or artifact at a user-selected path. Never derive
/// the destination from server metadata. Existing files and symlinks are
/// left intact. Files start with owner-only access on Unix.
pub fn save_export(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
    let path = path.as_ref();
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn exports_refuse_overwrites_and_leave_no_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result.bin");
        save_export(&path, b"\x00\xff").unwrap();
        let error = save_export(&path, b"other").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"\x00\xff");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn exported_files_are_private_and_destination_symlinks_are_not_followed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.txt");
        let link = dir.path().join("link");
        save_export(&path, b"text").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        symlink(&path, &link).unwrap();
        assert!(save_export(&link, b"other").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"text");
    }
}
