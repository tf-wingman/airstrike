//! Keep discovery input finite and auditable. The digest identifies this
//! exact sample, including its file hashes.

use std::{collections::HashSet, fs::File, io};

use airstrike_model::digest;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{excerpt, filesystem, inventory, selection};

pub(super) const MAX_CONTEXT: usize = 32 * 1024;
const MAX_FILES: usize = 48;
const MAX_INSPECTED: usize = 128;
const MAX_INPUT: usize = 2 * 1024 * 1024;
const MAX_FILE: usize = 128 * 1024;

pub(super) fn render(root: &File) -> io::Result<String> {
    let inventory = inventory::scan(root)?;
    let candidates = selection::prioritize(inventory.files);
    let mut truncated = inventory.truncated || candidates.len() > MAX_INSPECTED;
    let mut files = Vec::new();
    let mut input_left = MAX_INPUT;
    // Reserve room for the envelope, digest and array separators.
    let mut output_left = MAX_CONTEXT - 512;
    for candidate in candidates.into_iter().take(MAX_INSPECTED) {
        if files.len() == MAX_FILES || input_left == 0 {
            truncated = true;
            break;
        }
        let Ok(source) = filesystem::text(root, &candidate.path, input_left.min(MAX_FILE)) else {
            truncated = true;
            continue;
        };
        input_left -= source.len();
        let Some(record) = excerpt::sample(candidate, &source) else {
            truncated = true;
            continue;
        };
        let length = serde_json::to_vec(&record)?.len() + 1;
        if length > output_left {
            truncated = true;
            break;
        }
        output_left -= length;
        files.push(record);
    }
    verify(root, &files)?;
    let snapshot = json!({
        "format": "airstrike.source.v1",
        "untrusted": true,
        "sample_digest": digest(&files),
        "truncated": truncated,
        "files": files,
    });
    let encoded = serde_json::to_string(&snapshot)?;
    if encoded.len() > MAX_CONTEXT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(encoded)
}

// A working copy may change during a scan. Re-read current exclusions and
// check every sampled file before handing the complete sample to an Agent.
fn verify(root: &File, files: &[excerpt::Excerpt]) -> io::Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let eligible: HashSet<_> = inventory::scan(root)?.files.into_iter().collect();
    for file in files {
        if !eligible.contains(&file.path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let current = filesystem::text(root, &file.path, file.bytes)?;
        if hex::encode(Sha256::digest(current.as_bytes())) != file.sha256 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Sources;
    use airstrike_model::Target;
    use serde_json::Value;
    use std::{collections::BTreeMap, fs, os::unix::fs::symlink};
    use uuid::Uuid;

    #[test]
    fn discard_samples_if_source_or_exclusions_changed_while_reading() {
        let project = tempfile::tempdir().unwrap();
        let readme = project.path().join("README.md");
        let grant = crate::discovery::pin(project.path()).unwrap();
        fs::write(&readme, "safe").unwrap();
        let selected = selection::prioritize(inventory::scan(&grant).unwrap().files);
        let files = [excerpt::sample(selected.into_iter().next().unwrap(), "safe").unwrap()];
        verify(&grant, &files).unwrap();

        fs::write(&readme, "edit").unwrap();
        assert_eq!(
            verify(&grant, &files).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        fs::write(&readme, "safe").unwrap();
        fs::write(project.path().join(".airstrikeignore"), "*.md").unwrap();
        assert_eq!(
            verify(&grant, &files).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[tokio::test]
    async fn editable_locators_never_select_the_source_and_repeated_samples_are_stable() {
        let project = tempfile::tempdir().unwrap();
        let unrelated = tempfile::tempdir().unwrap();
        let readme = project.path().join("README.md");
        fs::write(&readme, "Try the upload flow").unwrap();
        fs::write(project.path().join("Makefile"), "test:\n\ttouch ran").unwrap();
        fs::write(project.path().join(".gitignore"), "ignored.rs").unwrap();
        fs::write(project.path().join("ignored.rs"), "forbidden").unwrap();
        fs::write(
            project.path().join("settings.ts"),
            "const API_KEY = 'forbidden'",
        )
        .unwrap();
        fs::write(unrelated.path().join("README.md"), "forbidden").unwrap();

        let mut target = Target {
            id: Uuid::now_v7(),
            source: unrelated.path().display().to_string(),
            ..Default::default()
        };
        let sources = Sources::new(BTreeMap::from([(target.id, project.path().into())])).unwrap();
        let sample = sources.context(&target).await.unwrap();
        let parsed: Value = serde_json::from_str(&sample).unwrap();
        assert_eq!(parsed["untrusted"], true);
        assert_eq!(
            parsed["files"][0]["lines"][0],
            json!([1, "Try the upload flow"])
        );
        assert_eq!(parsed["files"][1]["path"], "Makefile");
        assert_eq!(parsed["sample_digest"], digest(&parsed["files"]));
        assert!(!project.path().join("ran").exists());
        assert!(!sample.contains("forbidden"));
        assert!(!sample.contains(&target.source));
        assert_eq!(sample, sources.context(&target).await.unwrap());
        fs::write(readme, "Different content").unwrap();
        assert_ne!(sample, sources.context(&target).await.unwrap());

        target.archived = true;
        assert!(sources.context(&target).await.is_err());
        target.id = Uuid::now_v7();
        assert!(sources.context(&target).await.unwrap().is_empty());
    }

    #[test]
    fn bound_serialized_bytes_including_escaped_content() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..60 {
            fs::write(
                dir.path().join(format!("{i}.md")),
                ("\"".repeat(240) + "\n").repeat(6),
            )
            .unwrap();
        }
        let sample = render(&crate::discovery::pin(dir.path()).unwrap()).unwrap();
        let parsed: Value = serde_json::from_str(&sample).unwrap();
        assert!(sample.len() <= MAX_CONTEXT);
        assert!(parsed["truncated"].as_bool().unwrap());
    }

    #[tokio::test]
    async fn policy_errors_never_expose_paths() {
        let project = tempfile::tempdir().unwrap();
        symlink("absent", project.path().join(".gitignore")).unwrap();
        let target = Target {
            id: Uuid::now_v7(),
            ..Default::default()
        };
        let sources = Sources::new(BTreeMap::from([(target.id, project.path().into())])).unwrap();
        let error = sources.context(&target).await.unwrap_err();
        assert!(!error.contains(&project.path().display().to_string()));
    }
}
