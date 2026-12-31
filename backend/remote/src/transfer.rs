//! Stream a materialized Git tree as regular files. No archive extraction,
//! absolute host paths, repository metadata, special files or shared mounts.

use anyhow::{Result, ensure};
use std::path::Path;
use tokio::{
    fs::{self, File},
    io::{self, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
};

const MAX_FILES: usize = 50_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PATH: usize = 4096;
const DIRECTORY: u8 = 2;

fn relative(path: &str, directory: bool) -> Result<()> {
    ensure!(
        path.len() <= MAX_PATH
            && !path.contains(['\\', ':'])
            && !path.chars().any(char::is_control)
            && path
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git")),
        "expected a path inside the snapshot"
    );
    // A case directory can describe a password change. Apply the credential
    // policy to each complete file path, including all of its parents.
    ensure!(
        directory || !airstrike_discovery::credential_path(path),
        "credential file in remote snapshot"
    );
    Ok(())
}

async fn copy(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    size: u64,
) -> Result<()> {
    ensure!(
        io::copy(&mut from.take(size), to).await? == size,
        "snapshot file was cut short"
    );
    Ok(())
}

// Records carry the path length, UTF-8 path, kind and, for files, size and bytes.
// Send parents first. A zero path length ends the snapshot.
pub(crate) async fn send(to: &mut (impl AsyncWrite + Unpin), root: &Path) -> Result<()> {
    let mut dirs = vec![root.to_owned()];
    let mut count = 0;
    let mut budget = MAX_BYTES;
    while let Some(dir) = dirs.pop() {
        let mut entries = fs::read_dir(dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            count += 1;
            ensure!(count <= MAX_FILES, "remote snapshot exceeds 50,000 entries");
            let path = entry.path();
            let name = path
                .strip_prefix(root)?
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("remote snapshots require UTF-8 paths"))?;
            let kind = entry.file_type().await?;
            relative(name, kind.is_dir())?;
            ensure!(
                kind.is_file() || kind.is_dir(),
                "remote snapshot contains a link or special file"
            );
            to.write_u16(name.len() as u16).await?;
            to.write_all(name.as_bytes()).await?;
            if kind.is_dir() {
                to.write_u8(DIRECTORY).await?;
                dirs.push(path);
                continue;
            }
            let mut file = File::open(&path).await?;
            let info = file.metadata().await?;
            ensure!(info.is_file(), "expected a regular snapshot file");
            ensure!(info.len() <= budget, "remote snapshot exceeds 512 MiB");
            budget -= info.len();
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::MetadataExt;
                ensure!(info.nlink() == 1, "remote snapshot contains a hard link");
                info.mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            to.write_u8(executable.into()).await?;
            to.write_u64(info.len()).await?;
            copy(&mut file, to, info.len()).await?;
        }
    }
    to.write_u16(0).await?;
    Ok(())
}

pub(crate) async fn receive(from: &mut (impl AsyncRead + Unpin), root: &Path) -> Result<()> {
    fs::create_dir(root).await?;
    let mut budget = MAX_BYTES;
    let mut count = 0;
    loop {
        let length = from.read_u16().await? as usize;
        if length == 0 {
            return Ok(());
        }
        count += 1;
        ensure!(
            count <= MAX_FILES && length <= MAX_PATH,
            "remote snapshot exceeds limits"
        );
        let mut bytes = vec![0; length];
        from.read_exact(&mut bytes).await?;
        let name = std::str::from_utf8(&bytes)?;
        let kind = from.read_u8().await?;
        relative(name, kind == DIRECTORY)?;
        let path = root.join(name);
        if kind == DIRECTORY {
            fs::create_dir(path).await?;
            continue;
        }
        let size = from.read_u64().await?;
        ensure!(size <= budget && kind <= 1, "invalid remote file metadata");
        budget -= size;
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(if kind == 1 { 0o700 } else { 0o600 });
        let mut file = options.open(path).await?;
        copy(from, &mut file, size).await?;
        file.flush().await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn retain_binary_bytes_empty_directories_and_executable_mode() -> Result<()> {
        let tree = tempdir()?;
        fs::create_dir_all(tree.path().join("bin/empty")).await?;
        let exe = tree.path().join("bin/a b");
        let data = [0xff, 0, b'\n', 0x7f];
        fs::write(&exe, data).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755)).await?;
        }
        let mut bytes = Vec::new();
        send(&mut bytes, tree.path()).await?;
        let target = tree.path().join("second");
        receive(&mut &bytes[..], &target).await?;
        assert!(target.join("bin/empty").is_dir());
        assert_eq!(fs::read(target.join("bin/a b")).await?, data);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(target.join("bin/a b"))
                .await?
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        Ok(())
    }

    #[tokio::test]
    async fn reject_escapes_duplicate_files_and_truncation() -> Result<()> {
        for path in [
            "../a",
            "/root",
            "bin/../b",
            "c:\\c",
            ".git/config",
            "d/.ENV",
            ".ssh/config",
            "d/id_rsa",
        ] {
            assert!(relative(path, false).is_err(), "{path}");
        }
        assert!(relative("tests/change-password", true).is_ok());
        assert!(relative("tests/change-password/rows.json", false).is_ok());
        assert!(relative("tests/credentials/rows.json", false).is_err());
        assert!(relative("tests/.git", true).is_err());
        let tree = tempdir()?;
        fs::write(tree.path().join("a"), b"payload").await?;
        let mut bytes = Vec::new();
        send(&mut bytes, tree.path()).await?;
        let mut short = &bytes[..bytes.len() - 3];
        assert!(
            receive(&mut short, &tree.path().join("short"))
                .await
                .is_err()
        );
        let duplicate = [&bytes[..bytes.len() - 2], &bytes[..]].concat();
        assert!(
            receive(&mut &duplicate[..], &tree.path().join("duplicate"))
                .await
                .is_err()
        );
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reject_links_credential_files_and_oversized_snapshots() -> Result<()> {
        let root = tempdir()?;
        let tree = root.path().join("snapshot");
        fs::create_dir(&tree).await?;
        let file = root.path().join("other");
        fs::write(&file, "example").await?;
        let link = tree.join("link");
        fs::symlink(&file, &link).await?;
        assert!(send(&mut io::sink(), &tree).await.is_err());
        fs::remove_file(&link).await?;
        fs::hard_link(&file, &link).await?;
        assert!(send(&mut io::sink(), &tree).await.is_err());
        fs::remove_file(&link).await?;
        let private = tree.join(".env");
        fs::write(&private, "example").await?;
        let mut bytes = Vec::new();
        assert!(send(&mut bytes, &tree).await.is_err());
        assert!(bytes.is_empty());
        fs::remove_file(&private).await?;
        File::create(&link).await?.set_len(MAX_BYTES + 1).await?;
        let msg = send(&mut io::sink(), &tree).await.unwrap_err().to_string();
        assert!(msg.contains("512 MiB"));
        Ok(())
    }
}
