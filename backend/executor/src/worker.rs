//! Both discovery and execution pass through the same authorization and
//! isolation. Save command output before reconciling individual verdicts.

use airstrike_remote::AuthorizedRemote;
use airstrike_sandbox::{Invocation, Outcome};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::watch;

use crate::{
    Campaign, Workspace,
    checkpoint::{State, Store, atomic, private_dir},
    plan::{Phase, authorize},
};

pub(crate) struct Worker {
    command: Invocation,
    route: Option<AuthorizedRemote>,
}

/// Process observations from one collection or test invocation. Raw streams
/// are kept as individual files. The manifest is published last.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub elapsed_ms: u64,
    pub process: Outcome,
}

impl Worker {
    pub fn prepare(
        campaign: &Campaign,
        ws: &Workspace,
        store: &Store,
        state: &mut State,
        index: usize,
        timeout: Duration,
    ) -> Result<Self> {
        let batch = &state.batches[index];
        let profile = &campaign.profiles[batch.profile];
        let target = &campaign.targets[batch.target];
        authorize(profile, target)?;
        let route = if target.id == "local" {
            None
        } else {
            Some(
                ws.remote
                    .get(&target.id)
                    .context("No authorized route for this target")?
                    .clone(),
            )
        };
        let native = match batch.phase {
            Phase::Collect => profile.collection()?,
            Phase::Execute => {
                ensure!(
                    batch
                        .remaining
                        .iter()
                        .all(|m| batch.collected.contains(&m.row)),
                    "Requested test was not collected"
                );
                profile.execution(&batch.ids(campaign))?
            }
            Phase::Done => anyhow::bail!("Assignment already finished"),
        };
        let mut command = Invocation::new(
            ws.tests.clone(),
            ws.source.clone(),
            native.program,
            native.args,
            timeout.min(Duration::from_secs(profile.timeout_secs)),
        );
        command.product_dir.clone_from(&ws.product_dir);
        command.env = native.env;
        command.inputs = native.files;
        command.outputs = native.report.into_iter().chain(native.events).collect();
        command.max_bytes = campaign.limits.max_bytes;
        for id in &profile.resources {
            let path = store.acquire(state, id)?;
            command.resources.insert(id.clone(), path);
        }
        command.validate()?;
        Ok(Self { command, route })
    }

    pub async fn run(self, cancel: watch::Receiver<bool>) -> Result<Receipt> {
        let start = Instant::now();
        let process = match self.route {
            Some(route) => airstrike_remote::run(&route, &self.command, cancel).await?,
            None => airstrike_sandbox::run(&self.command, cancel).await?,
        };
        Ok(Receipt {
            elapsed_ms: start.elapsed().as_millis() as u64,
            process,
        })
    }
}

fn write_new(dir: &Path, name: &str, content: &str) -> Result<()> {
    let mut file = File::create_new(dir.join(name))?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

fn read_file(dir: &Path, name: &str, max_bytes: usize) -> Result<String> {
    let path = dir.join(name);
    let md = path.symlink_metadata()?;
    ensure!(
        md.is_file() && md.nlink() == 1 && md.len() <= max_bytes as u64,
        "Invalid evidence file"
    );
    Ok(fs::read_to_string(path)?)
}

impl Receipt {
    pub fn paths(&self, serial: u64) -> Vec<String> {
        ["process.json", "stdout.log", "stderr.log"]
            .into_iter()
            .chain(self.process.files.keys().map(String::as_str))
            .map(|name| format!("invocation-{serial}/{name}"))
            .collect()
    }

    pub fn persist(&self, ws: &Workspace, serial: u64) -> Result<()> {
        let dir = ws.output.join(format!("invocation-{serial}"));
        private_dir(&dir)?;
        let p = &self.process;
        write_new(&dir, "stdout.log", &p.stdout)?;
        write_new(&dir, "stderr.log", &p.stderr)?;
        let mut process = Outcome {
            code: p.code,
            timed_out: p.timed_out,
            cancelled: p.cancelled,
            truncated: p.truncated,
            issues: p.issues.clone(),
            cleanup_error: p.cleanup_error.clone(),
            ..Default::default()
        };
        for (name, bytes) in &p.files {
            ensure!(
                matches!(name.as_str(), "junit.xml" | "events.jsonl"),
                "Unexpected output file"
            );
            write_new(&dir, name, bytes)?;
            process.files.insert(name.clone(), String::new());
        }
        atomic(
            &dir,
            "process.json",
            &Self {
                elapsed_ms: self.elapsed_ms,
                process,
            },
        )
    }

    pub fn load(ws: &Workspace, serial: u64, max_bytes: usize) -> Result<Self> {
        let dir = ws.output.join(format!("invocation-{serial}"));
        ensure!(dir.symlink_metadata()?.is_dir(), "Missing process output");
        let mut receipt: Self =
            serde_json::from_str(&read_file(&dir, "process.json", 1024 * 1024)?)?;
        let p = &mut receipt.process;
        let mut read = |name: &str| {
            read_file(&dir, name, max_bytes).unwrap_or_else(|_| {
                p.issues.push(format!(
                    "Evidence unavailable at invocation-{serial}/{name}"
                ));
                String::new()
            })
        };
        p.stdout = read("stdout.log");
        p.stderr = read("stderr.log");
        for (name, bytes) in &mut p.files {
            ensure!(
                matches!(name.as_str(), "junit.xml" | "events.jsonl"),
                "Unexpected output file"
            );
            *bytes = read(name);
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::campaign;

    fn workspace() -> (tempfile::TempDir, Workspace) {
        let root = tempfile::tempdir().unwrap();
        let tests = root.path().join("tests");
        let output = root.path().join("output");
        private_dir(&tests).unwrap();
        private_dir(&output).unwrap();
        (root, Workspace::new(tests, None, output))
    }

    #[test]
    fn execution_rechecks_permissions_and_the_native_selection() {
        let (_root, ws) = workspace();
        let mut c = campaign();
        let (store, mut state) = Store::create(&c, &ws).unwrap();
        let timeout = Duration::from_secs(2);
        let worker = Worker::prepare(&c, &ws, &store, &mut state, 0, timeout).unwrap();
        assert_eq!(worker.command.timeout, timeout);
        assert!(worker.command.args.contains(&"--collect-only".to_string()));
        state.batches[0].phase = Phase::Execute;
        assert!(Worker::prepare(&c, &ws, &store, &mut state, 0, timeout).is_err());
        state.batches[0].collected.insert(0);
        let worker = Worker::prepare(&c, &ws, &store, &mut state, 0, timeout).unwrap();
        assert!(worker.command.args.contains(&c.bindings[0].native_id));
        c.targets[0].id = "unknown".into();
        assert!(Worker::prepare(&c, &ws, &store, &mut state, 0, timeout).is_err());
        c.targets[0].id = "local".into();
        c.targets[0].runners.clear();
        assert!(Worker::prepare(&c, &ws, &store, &mut state, 0, timeout).is_err());
    }

    #[test]
    fn output_is_append_only_and_partial_recovery_does_not_discard_events() {
        let (_root, ws) = workspace();
        let mut receipt = Receipt {
            elapsed_ms: 30,
            process: Outcome {
                code: Some(1),
                stdout: "failure".into(),
                ..Default::default()
            },
        };
        receipt
            .process
            .files
            .insert("events.jsonl".into(), "evidence".into());
        receipt.persist(&ws, 1).unwrap();
        assert!(receipt.persist(&ws, 1).is_err());
        receipt.persist(&ws, 2).unwrap();
        let restored = Receipt::load(&ws, 1, 1024).unwrap();
        assert_eq!(restored.process.stdout, "failure");
        assert_eq!(restored.process.code, Some(1));
        assert_eq!(restored.paths(1), receipt.paths(1));
        fs::remove_file(ws.output.join("invocation-1/stdout.log")).unwrap();
        let partial = Receipt::load(&ws, 1, 1024).unwrap();
        assert!(!partial.process.issues.is_empty());
        assert_eq!(partial.process.files["events.jsonl"], "evidence");
    }
}
