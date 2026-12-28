//! The object name comes only from service IDs. Worker-supplied file names
//! and media types are display metadata and never used for addressing.

use airstrike_model::Artifact;
use airstrike_workers::WorkerFile;
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(super) const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn key(target: Uuid, run: Uuid, id: Uuid) -> String {
    format!("v1-{}-{}-{}", target.simple(), run.simple(), id.simple())
}

fn validate(name: &str, media_type: &str, bytes: u64) -> Result<()> {
    ensure!(bytes <= MAX_BYTES, "Attachment exceeds the size limit");
    ensure!(
        name.len() <= 255
            && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
            && !name.ends_with([' ', '.']),
        "Invalid attachment name"
    );
    let token = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    ensure!(
        media_type.len() <= 255
            && media_type
                .split_once('/')
                .is_some_and(|(a, b)| token(a) && token(b)),
        "Invalid attachment media type"
    );
    Ok(())
}

pub(super) fn describe(file: &WorkerFile) -> Result<Artifact> {
    let bytes = file.data.len() as u64;
    validate(&file.name, &file.media_type, bytes)?;
    Ok(Artifact {
        id: Uuid::now_v7(),
        name: file.name.clone(),
        media_type: file.media_type.clone(),
        digest: hex::encode(Sha256::digest(&file.data)),
        bytes,
    })
}

/// A stored reference cannot redirect a read into another run or Target.
pub(super) fn verify_reference(
    target: Uuid,
    run: Uuid,
    id: Uuid,
    stored_key: &str,
    artifact: &Artifact,
) -> Result<()> {
    ensure!(
        artifact.id == id && stored_key == key(target, run, id),
        "Evidence reference mismatch"
    );
    validate(&artifact.name, &artifact.media_type, artifact.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_describes_raw_bytes_and_is_bound_to_one_run() -> Result<()> {
        let file = WorkerFile {
            name: "capture-1.png".into(),
            media_type: "image/png".into(),
            data: b"abc".to_vec(),
        };
        let a = describe(&file)?;
        assert_eq!(a.bytes, 3);
        assert_eq!(
            a.digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let (target, run) = (Uuid::now_v7(), Uuid::now_v7());
        let name = key(target, run, a.id);
        verify_reference(target, run, a.id, &name, &a)?;
        assert!(verify_reference(run, target, a.id, &name, &a).is_err());
        assert!(verify_reference(target, run, a.id, "../file", &a).is_err());
        assert!(verify_reference(target, run, a.id, &name, &describe(&file)?).is_err());
        Ok(())
    }

    #[test]
    fn rejects_oversized_objects_paths_and_header_injection() {
        for name in ["", "../x", "a/b", "a\\b", "a\n", "a\"", "."] {
            assert!(validate(name, "image/png", 1).is_err());
        }
        for kind in ["", "image", "image/", "x/y/z", "text/plain\r\nx"] {
            assert!(validate("evidence", kind, 1).is_err());
        }
        assert!(validate("_build-observation.json", "application/json", 64).is_ok());
        assert!(validate("receipt", "application/test+json", MAX_BYTES).is_ok());
        assert!(validate("receipt", "application/json", MAX_BYTES + 1).is_err());
    }
}
