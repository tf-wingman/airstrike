//! Both discovery and execution pass through the same authorization and
//! isolation. Save command output before reconciling individual verdicts.

use airstrike_remote::AuthorizedRemote;
use airstrike_sandbox::{Invocation, Outcome, decode_screenshot, encode_screenshot, is_screenshot};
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
    plan::{Batch, Phase, authorize},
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
        let mut screenshots = Vec::new();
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
                let ids = batch.ids(campaign);
                screenshots = profile.screenshots(&ids);
                profile.execution(&ids)?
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
        command.outputs = native
            .report
            .into_iter()
            .chain(native.events)
            .chain(screenshots)
            .collect();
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

fn write_new(dir: &Path, name: &str, content: impl AsRef<[u8]>) -> Result<()> {
    let mut file = File::create_new(dir.join(name))?;
    file.write_all(content.as_ref())?;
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
    if is_screenshot(name) {
        encode_screenshot(&fs::read(path)?, max_bytes)
    } else {
        Ok(fs::read_to_string(path)?)
    }
}

impl Receipt {
    // The manifest and text streams apply to all attempts. A PNG belongs
    // only to its failed native ID and retry within this invocation.
    pub fn paths(&self, serial: u64) -> Vec<String> {
        ["process.json", "stdout.log", "stderr.log"]
            .into_iter()
            .chain(
                self.process
                    .files
                    .keys()
                    .map(String::as_str)
                    .filter(|name| matches!(*name, "junit.xml" | "events.jsonl")),
            )
            .map(|name| format!("invocation-{serial}/{name}"))
            .collect()
    }

    // Check the native Playwright verdict before retaining any pixels.
    // Never read a path supplied in a reporter attachment.
    fn failed_slots(&self, campaign: &Campaign, batch: &Batch) -> Vec<String> {
        if batch.phase != Phase::Execute
            || !self.process.files.keys().any(|name| is_screenshot(name))
        {
            return Vec::new();
        }
        let ids = batch.ids(campaign);
        let profile = &campaign.profiles[batch.profile];
        let permitted = profile.screenshots(&ids);
        if permitted.is_empty() {
            return permitted;
        }
        profile
            .parse(&ids, &self.process.stdout, None, None)
            .attempts
            .into_iter()
            .filter(|attempt| attempt.outcome == crate::Outcome::Failed)
            .filter_map(|attempt| {
                let row = ids.iter().position(|id| *id == attempt.native_id)? + 1;
                let name = format!("screenshot-{row}-{}.png", attempt.attempt);
                permitted.contains(&name).then_some(name)
            })
            .collect()
    }

    pub fn persist(
        &mut self,
        ws: &Workspace,
        serial: u64,
        campaign: &Campaign,
        batch: &Batch,
    ) -> Result<()> {
        let dir = ws.output.join(format!("invocation-{serial}"));
        private_dir(&dir)?;
        let allowed = self.failed_slots(campaign, batch);
        let p = &mut self.process;
        write_new(&dir, "stdout.log", &p.stdout)?;
        write_new(&dir, "stderr.log", &p.stderr)?;
        p.files.retain(|name, encoded| {
            if !is_screenshot(name) {
                return true;
            }
            if !allowed.contains(name) {
                p.issues.push(format!(
                    "Discarded {name} without a matching failed attempt."
                ));
                return false;
            }
            if decode_screenshot(encoded, campaign.limits.max_bytes)
                .and_then(|png| write_new(&dir, name, png))
                .is_err()
            {
                p.issues.push(format!("Screenshot {name} unavailable."));
                return false;
            }
            encoded.clear();
            true
        });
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
            if !is_screenshot(name) {
                ensure!(
                    matches!(name.as_str(), "junit.xml" | "events.jsonl"),
                    "Unexpected output file"
                );
                write_new(&dir, name, bytes)?;
            }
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
        ensure!(
            p.files.keys().filter(|name| is_screenshot(name)).count() <= 6,
            "Too many screenshots in this invocation"
        );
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
                matches!(name.as_str(), "junit.xml" | "events.jsonl") || is_screenshot(name),
                "Unexpected output file"
            );
            *bytes = read(name);
        }
        p.files
            .retain(|name, bytes| !is_screenshot(name) || !bytes.is_empty());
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
    fn absent_permission_or_invalid_png_cannot_override_the_native_failure() {
        for opt_in in [false, true] {
            let (_root, ws) = workspace();
            let mut c = campaign();
            c.profiles[0].runner = crate::Runner::Playwright;
            if opt_in {
                c.profiles[0]
                    .env
                    .insert("TEST_CAPTURE_SCREENSHOTS".into(), "1".into());
            }
            c.bindings[0].native_id = "[one] › page.spec.js › read".into();
            let (_store, mut state) = Store::create(&c, &ws).unwrap();
            state.batches[0].phase = Phase::Execute;
            state.batches[0].active = Some(2);
            let name = "screenshot-1-1.png";
            let mut receipt = Receipt {
                elapsed_ms: 10,
                process: Outcome {
                    code: Some(1),
                    stdout: r#"{"suites":[{"title":"page.spec.js","specs":[{"file":"page.spec.js","title":"read","tests":[{"projectName":"one","results":[{"status":"failed","retry":0}]}]}]}]}"#.into(),
                    files: [(name.into(), "invalid".into())].into(),
                    ..Default::default()
                },
            };
            receipt.persist(&ws, 2, &c, &state.batches[0]).unwrap();
            assert!(!ws.output.join("invocation-2").join(name).exists());
            let saved = Receipt::load(&ws, 2, c.limits.max_bytes).unwrap();
            assert!(!saved.process.files.contains_key(name));
            assert!(saved.process.issues[0].contains(if opt_in {
                "unavailable"
            } else {
                "Discarded"
            }));
            state.receive(&c, 0, saved).unwrap();
            assert_eq!(state.run.results[0].outcome, crate::Outcome::Failed);
        }
    }

    #[test]
    fn output_is_append_only_and_partial_recovery_does_not_discard_events() {
        let (_root, ws) = workspace();
        let c = campaign();
        let (_, batches) = c.prepare().unwrap();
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
        receipt.persist(&ws, 1, &c, &batches[0]).unwrap();
        assert!(receipt.persist(&ws, 1, &c, &batches[0]).is_err());
        receipt.persist(&ws, 2, &c, &batches[0]).unwrap();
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
