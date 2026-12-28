//! All paths are resolved from the original grant, including ignore files.
//! Directory entries only suggest what to inspect. Recheck on each open.

use std::{
    fs::{File, Metadata},
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};

use rustix::fs::{Dir, Mode, OFlags, ResolveFlags, openat2};

fn beneath(root: &File, path: &Path, flags: OFlags) -> io::Result<File> {
    let fd = openat2(
        root,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?;
    Ok(File::from(fd))
}

pub(super) fn entries(root: &File, path: &Path) -> io::Result<Dir> {
    let dir = beneath(root, path, OFlags::RDONLY | OFlags::DIRECTORY)?;
    Ok(Dir::new(dir)?)
}

fn unchanged(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.nlink() == 1
        && b.nlink() == 1
}

pub(super) fn text(root: &File, path: &Path, limit: usize) -> io::Result<String> {
    // Classify before opening for I/O. Nonblocking mode protects the second
    // open if the file was swapped for a pipe between the two syscalls.
    let handle = beneath(root, path, OFlags::PATH)?;
    let original = handle.metadata()?;
    if !original.is_file() || original.nlink() != 1 || original.len() > limit as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }

    let file = beneath(
        root,
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY,
    )?;
    if !unchanged(&original, &file.metadata()?) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut output = String::new();
    (&file)
        .take(original.len() + 1)
        .read_to_string(&mut output)?;
    if output.len() as u64 != original.len()
        || output.contains('\0')
        || !unchanged(&original, &file.metadata()?)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn reject_links_and_absolute_or_upward_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        let outside = dir.path().join("outside");
        fs::write(&outside, "private").unwrap();
        symlink(&outside, root.join("link")).unwrap();
        symlink(dir.path(), root.join("parent")).unwrap();
        fs::hard_link(&outside, root.join("alias")).unwrap();

        let grant = super::super::pin(&root).unwrap();
        for path in [
            outside.as_path(),
            Path::new("../outside"),
            Path::new("link"),
            Path::new("parent/outside"),
            Path::new("alias"),
        ] {
            assert!(text(&grant, path, 8).is_err());
        }
        assert!(entries(&grant, Path::new("parent")).is_err());
    }

    #[test]
    fn read_only_small_stable_utf8_files_from_original_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("readme"), "good").unwrap();
        fs::write(root.join("binary"), "a\0b").unwrap();
        let grant = super::super::pin(&root).unwrap();

        fs::rename(&root, dir.path().join("org")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join("readme"), "fake").unwrap();
        assert_eq!(text(&grant, Path::new("readme"), 4).unwrap(), "good");
        assert!(text(&grant, Path::new("readme"), 3).is_err());
        assert!(text(&grant, Path::new("binary"), 3).is_err());
        assert!(text(&grant, Path::new("."), 4096).is_err());
    }
}
