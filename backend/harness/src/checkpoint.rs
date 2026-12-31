//! Private, disposable replies. Recovery returns a proposal to the same
//! validation path as a live turn. It cannot publish files or grant approval.
use airstrike_codex::{MODEL, Request};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, os::unix::fs::MetadataExt, path::Path};
use tempfile::NamedTempFile;

#[derive(Serialize, Deserialize)]
pub(crate) struct Completed {
    pub thread_id: String,
    pub turn_id: String,
    pub model: String,
    pub value: Value,
}

// Bind the bytes to the controller's workflow directory and request key.
fn checksum(path: &Path, data: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(path.as_os_str().as_encoded_bytes())
        .chain_update(data)
        .finalize()
        .into()
}

impl Completed {
    pub fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_vec(self)?;
        let mut temp = NamedTempFile::new_in(path.parent().expect("checkpoint directory"))?;
        temp.write_all(&checksum(path, &data))?;
        temp.write_all(&data)?;
        temp.persist(path)?;
        Ok(())
    }

    pub fn recover(path: &Path, request: &Request) -> Option<Self> {
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 || meta.len() > 32 << 20
        {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        let (digest, data) = bytes.split_at_checked(32)?;
        if digest != checksum(path, data) {
            return None;
        }
        let saved: Self = serde_json::from_slice(data).ok()?;
        (saved.model == MODEL
            && !saved.thread_id.is_empty()
            && !saved.turn_id.is_empty()
            && request.accepts_checkpoint(&saved.value))
        .then_some(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reject_partial_altered_misplaced_or_invalid_replies() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("first");
        let request = Request::new("scope", "private prompt").schema(json!({"type":"integer"}));
        let mut saved = Completed {
            thread_id: "thread".into(),
            turn_id: "turn".into(),
            model: MODEL.into(),
            value: json!(41),
        };
        saved.save(&path)?;
        assert_eq!(fs::metadata(&path)?.mode() & 0o777, 0o600);
        assert!(Completed::recover(&path, &request).is_some());
        let other = dir.path().join("other");
        fs::copy(&path, &other)?;
        assert!(Completed::recover(&other, &request).is_none());
        let mut bytes = fs::read(&path)?;
        assert!(!String::from_utf8_lossy(&bytes).contains("private prompt"));
        let last_digit = bytes.len() - 2;
        bytes[last_digit] = b'2';
        fs::write(&path, &bytes)?;
        assert!(Completed::recover(&path, &request).is_none());
        fs::write(&path, &bytes[..8])?;
        assert!(Completed::recover(&path, &request).is_none());
        saved.value = json!("wrong type");
        saved.save(&path)?;
        assert!(Completed::recover(&path, &request).is_none());
        saved.value = json!(41);
        saved.model = "other".into();
        saved.save(&path)?;
        assert!(Completed::recover(&path, &request).is_none());
        Ok(())
    }
}
