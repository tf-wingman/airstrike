//! Shared stage inputs and proposals. Only the server can publish a proposal.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

/// Context safe to share with a worker. Excludes host paths, SSH routes and credentials.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub source_revision: String,
    pub test_revision: String,
    pub inputs: Value,
    pub notes: String,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub inspect_tests: bool,
    pub targets: Value,
    pub max_cases: usize,
    pub parallel: usize,
    pub runner_secs: u64,
    pub timeout_secs: u64,
}

/// A stage cannot silently replace another worker's proposal for the same path.
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub files: BTreeMap<String, String>,
    pub message: String,
    pub gaps: Vec<String>,
}

impl Output {
    pub fn put_json(&mut self, path: impl Into<String>, value: &impl Serialize) -> Result<()> {
        let path = path.into();
        check_path(&path)?;
        ensure!(
            !self.files.contains_key(&path),
            "Duplicate proposal for {path}"
        );
        self.files
            .insert(path, serde_json::to_string_pretty(value)? + "\n");
        Ok(())
    }
}

fn check_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && !path.contains(['\\', '\0'])
            && path
                .split('/')
                .all(|part| !part.is_empty() && !part.starts_with('.'))
            && Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "Expected a relative asset path"
    );
    ensure!(
        !matches!(path.split('/').next(), Some("runs")),
        "Run output is not a test asset"
    );
    Ok(())
}

/// Only the backend materializes the immutable, link-free Git snapshot.
fn asset(root: &Path, path: &str) -> Result<PathBuf> {
    check_path(path)?;
    let mut found = root.to_path_buf();
    for part in path.split('/') {
        found.push(part);
        ensure!(!found.is_symlink(), "Linked test asset at {path}");
    }
    Ok(found)
}

fn list_assets(root: &Path, prefix: &str, paths: &mut Vec<String>) -> Result<()> {
    let dir = asset(root, prefix)?;
    if !dir.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Non UTF-8 asset name"))?;
        let path = format!("{prefix}/{name}");
        check_path(&path)?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list_assets(root, &path, paths)?;
        } else {
            ensure!(kind.is_file(), "Unexpected test asset at {path}");
            paths.push(path);
        }
    }
    Ok(())
}

mod checkpoint;
mod stage;
pub use stage::{Event, Stage};
mod ordered;
pub use ordered::{MAX_CASE_BATCH, group_cases, ordered};

impl Stage {
    pub fn read(&self, path: &str) -> Result<String> {
        fs::read_to_string(asset(&self.tests, path)?).with_context(|| format!("Cannot read {path}"))
    }

    pub fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        serde_json::from_str(&self.read(path)?).with_context(|| format!("Cannot parse {path}"))
    }

    pub fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let mut result = Vec::new();
        list_assets(&self.tests, prefix.trim_end_matches('/'), &mut result)?;
        result.sort();
        Ok(result)
    }
}
