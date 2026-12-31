//! The local Linux worker runs one approved native command per private sandbox.
//! Only the worker supplies host paths. Never deserialize an Invocation from a profile.

mod capture;
mod process;
mod screenshot;
pub use capture::scrub;
pub use process::run;
pub use screenshot::{decode_screenshot, encode_screenshot, is_screenshot};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    time::Duration,
};

/// One collection or execution request. The caller owns the two materialized
/// snapshots and each private resource directory for the duration of the call.
#[derive(Clone)]
pub struct Invocation {
    pub test_dir: PathBuf,
    pub source_dir: Option<PathBuf>,
    /// Worker-provisioned build files, separate from both repositories.
    pub product_dir: Option<PathBuf>,
    pub program: String,
    pub args: Vec<String>,
    pub timeout: Duration,
    pub cwd: PathBuf,
    /// Additional single-component file names relative to the test snapshot.
    pub inputs: BTreeMap<String, String>,
    /// Optional evidence file names relative to the sandbox output directory.
    pub outputs: Vec<String>,
    /// Exclusive, worker-owned directories, each mounted under its own ID.
    pub resources: BTreeMap<String, PathBuf>,
    pub max_bytes: usize,
    pub env: BTreeMap<String, String>,
    /// Extra values to suppress in all output. These never enter the child.
    pub redact: Vec<String>,
}

impl Invocation {
    pub fn new(
        test_dir: PathBuf,
        source_dir: Option<PathBuf>,
        program: String,
        args: Vec<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            test_dir,
            source_dir,
            product_dir: None,
            program,
            args,
            timeout,
            cwd: ".".into(),
            inputs: BTreeMap::new(),
            outputs: vec![],
            resources: BTreeMap::new(),
            max_bytes: 8 * 1024 * 1024,
            env: BTreeMap::new(),
            redact: vec![],
        }
    }
}

/// Process observations only. A zero exit code does not establish a case verdict.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    /// Text evidence, except that approved screenshot names carry base64 PNG.
    pub files: BTreeMap<String, String>,
    pub issues: Vec<String>,
    pub cleanup_error: Option<String>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !matches!(name, "." | ".." | ".git")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn valid_env(key: &str, value: &str) -> bool {
    match key {
        "AIRSTRIKE_EVENTS" => value == "/output/events.jsonl",
        "PYTEST_DISABLE_PLUGIN_AUTOLOAD" | "PYTHONDONTWRITEBYTECODE" => value == "1",
        "CARGO_NET_OFFLINE" => value == "true",
        _ => valid_test_env(key, value),
    }
}

/// Profile variables are non-secret test parameters. The worker alone can
/// set runner flags, tool paths, output locations and other environment keys.
pub fn valid_test_env(key: &str, value: &str) -> bool {
    key.starts_with("TEST_")
        && key.len() > 5
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && ![
            "PASSWORD",
            "PASSWD",
            "TOKEN",
            "SECRET",
            "API_KEY",
            "APIKEY",
            "ACCESS_KEY",
            "CREDENTIAL",
            "PRIVATE_KEY",
            "AUTHORIZATION",
        ]
        .iter()
        .any(|word| key.contains(word))
        && !value.contains('\0')
}

fn check_dir(dir: &Path) -> Result<()> {
    ensure!(
        dir.is_absolute() && dir.parent().is_some() && dir.is_dir() && dir.canonicalize()? == dir,
        "expected a resolved private directory"
    );
    ensure!(
        dir.join(".git")
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "a live checkout cannot be mounted"
    );
    Ok(())
}

fn check_product(dir: &Path) -> Result<()> {
    check_dir(dir)?;
    let mut dirs = vec![dir.to_owned()];
    while let Some(path) = dirs.pop() {
        for item in std::fs::read_dir(path)? {
            let item = item?;
            let kind = item.file_type()?;
            ensure!(
                !item.file_name().as_encoded_bytes().starts_with(b"."),
                "hidden build entry"
            );
            if kind.is_dir() {
                dirs.push(item.path());
            } else {
                ensure!(kind.is_file(), "build must contain only regular files");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    ensure!(item.metadata()?.nlink() == 1, "linked build file");
                }
            }
        }
    }
    Ok(())
}

impl Invocation {
    /// Check the worker's inputs before mounting any paths or starting a child.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.program.as_str(), "pytest" | "cargo" | "playwright"),
            "unsupported native runner"
        );
        ensure!(
            !self.timeout.is_zero()
                && std::time::Instant::now()
                    .checked_add(self.timeout)
                    .is_some(),
            "invalid command deadline"
        );
        ensure!(
            (1..=64 * 1024 * 1024).contains(&self.max_bytes),
            "invalid output byte limit"
        );
        ensure!(
            self.env.iter().all(|(k, v)| valid_env(k, v)),
            "unsupported environment override"
        );
        ensure!(
            self.outputs.iter().all(|name| valid_name(name)),
            "invalid output name"
        );
        self.validate_screenshots()?;
        ensure!(
            self.cwd
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
            "invalid working directory"
        );
        check_dir(&self.test_dir)?;
        let work = self.test_dir.join(&self.cwd);
        ensure!(
            work.is_dir() && work.canonicalize()?.starts_with(&self.test_dir),
            "working directory outside snapshot"
        );
        for name in self.inputs.keys() {
            ensure!(
                valid_name(name)
                    && self
                        .test_dir
                        .join(name)
                        .symlink_metadata()
                        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound),
                "invalid or existing input name"
            );
        }
        let mut roots = vec![&self.test_dir];
        if let Some(dir) = &self.source_dir {
            check_dir(dir)?;
            roots.push(dir);
        }
        if let Some(dir) = &self.product_dir {
            check_product(dir)?;
            roots.push(dir);
        }
        for (id, dir) in &self.resources {
            ensure!(valid_name(id), "invalid resource id");
            check_dir(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                ensure!(
                    dir.metadata()?.permissions().mode() & 0o077 == 0,
                    "resource directory must be private"
                );
            }
            ensure!(
                !roots
                    .iter()
                    .any(|other| other.starts_with(dir) || dir.starts_with(other)),
                "resource mount overlaps another assignment"
            );
            roots.push(dir);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_environment_cannot_override_worker_flags() {
        assert!(valid_test_env("TEST_PORT", "80"));
        assert!(!valid_test_env("TEST_API_KEY", "example"));
        assert!(!valid_test_env("TEST_PORT", "8\0"));
        assert!(!valid_test_env("CARGO_NET_OFFLINE", "true"));
        assert!(valid_env("CARGO_NET_OFFLINE", "true"));
        assert!(!valid_env("CARGO_NET_OFFLINE", "false"));
    }

    #[test]
    fn reject_path_escape_and_privilege_overrides() {
        let temp = tempfile::tempdir().unwrap();
        let mut cmd = Invocation::new(
            temp.path().into(),
            None,
            "pytest".into(),
            vec![],
            Duration::from_secs(1),
        );
        cmd.validate().unwrap();
        for name in ["", ".", "..", "test/a", "/tmp/a", ".git", "file\n"] {
            cmd.outputs = vec![name.into()];
            assert!(cmd.validate().is_err());
        }
        cmd.outputs.clear();
        cmd.env.insert("TEST_WINDOW".into(), "15".into());
        cmd.validate().unwrap();
        for key in [
            "HOME",
            "AIRSTRIKE_SOURCE",
            "LD_PRELOAD",
            "PATH",
            "TEST_PASSWORD",
        ] {
            cmd.env.insert(key.into(), "test".into());
            assert!(cmd.validate().is_err());
            cmd.env.remove(key);
        }
        cmd.cwd = "..".into();
        assert!(cmd.validate().is_err());
        cmd.cwd = ".".into();
        cmd.program = "sh".into();
        assert!(cmd.validate().is_err());
    }

    #[test]
    fn reject_aliases_and_overwrites() {
        let temp = tempfile::tempdir().unwrap();
        let mut cmd = Invocation::new(
            temp.path().into(),
            None,
            "cargo".into(),
            vec![],
            Duration::from_secs(1),
        );
        cmd.resources.insert("cache".into(), temp.path().into());
        assert!(cmd.validate().is_err());
        cmd.resources.clear();
        std::fs::write(temp.path().join("selection"), "original").unwrap();
        cmd.inputs.insert("selection".into(), "another".into());
        assert!(cmd.validate().is_err());
        cmd.inputs.clear();
        std::fs::create_dir(temp.path().join(".git")).unwrap();
        assert!(cmd.validate().is_err());
    }
}
