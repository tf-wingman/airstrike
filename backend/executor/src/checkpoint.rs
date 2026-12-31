//! Keep one private checkpoint per run. A completion is durable before its
//! dependents can start. Report recovery never dispatches product actions.

use anyhow::{Context, Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::{self, DirBuilder, File},
    io::{BufWriter, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

use crate::{Campaign, Event, ManualObservation, RunResult, Workspace, plan::Batch};

#[derive(Serialize, Deserialize)]
pub(crate) struct State {
    pub run: RunResult,
    pub batches: Vec<Batch>,
    pub leases: BTreeMap<String, Lease>,
    pub serial: u64,
}

/// The identity, owner and release action are independent of runner output.
/// Only the exact scratch directory acquired for this run may be disposed.
#[derive(Serialize, Deserialize)]
pub(crate) struct Lease {
    dev: u64,
    ino: u64,
    pub held: bool,
    pub users: Vec<(usize, usize)>,
}

pub(crate) struct Store {
    pub dir: PathBuf,
    lock: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        // Closing our descriptor alone can leave a transient fork holding
        // the same lock when the server immediately reopens the checkpoint.
        let _ = self.lock.unlock();
    }
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let md = path.symlink_metadata()?;
    ensure!(
        md.is_file() && md.nlink() == 1,
        "Expected a regular checkpoint file"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub(crate) fn private_dir(path: &Path) -> Result<()> {
    DirBuilder::new().mode(0o700).create(path)?;
    Ok(())
}

pub(crate) fn atomic(dir: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let file = NamedTempFile::new_in(dir)?;
    {
        let mut writer = BufWriter::new(file.as_file());
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    file.persist(dir.join(name))?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

impl Store {
    fn lock(ws: &Workspace, new: bool) -> Result<Self> {
        let dir = ws.output.join(".executor");
        ensure!(
            ws.output.is_absolute() && ws.output.canonicalize()? == ws.output,
            "Invalid run output directory"
        );
        if new {
            private_dir(&dir).context("Run workspace already in use or not writable")?;
        }
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Invalid checkpoint directory"
        );
        let lock = File::open(&dir)?;
        lock.try_lock().context("Run has an active owner")?;
        Ok(Self { dir, lock })
    }

    pub fn create(campaign: &Campaign, ws: &Workspace) -> Result<(Self, State)> {
        let (run, batches) = campaign.prepare()?;
        let store = Self::lock(ws, true)?;
        atomic(&store.dir, "campaign.json", campaign)?;
        let state = State {
            run,
            batches,
            leases: BTreeMap::new(),
            serial: 0,
        };
        store.save(&state)?;
        Ok((store, state))
    }

    pub fn open(campaign: &Campaign, ws: &Workspace) -> Result<(Self, State)> {
        let store = Self::lock(ws, false)?;
        let frozen: Campaign = load(&store.dir.join("campaign.json"))?;
        ensure!(frozen == *campaign, "Campaign changed. Start a new run.");
        let state: State = load(&store.dir.join("checkpoint.json"))?;
        let (plan, batches) = campaign.prepare()?;
        ensure!(
            state.run.run_id == plan.run_id
                && state.run.source_revision == plan.source_revision
                && state.run.test_revision == plan.test_revision
                && state.run.results.len() == plan.results.len()
                && state.run.results.iter().zip(&plan.results).all(|(a, b)| {
                    a.case_id == b.case_id
                        && a.revision == b.revision
                        && a.variant_id == b.variant_id
                        && a.native_id == b.native_id
                        && a.profile_id == b.profile_id
                        && a.target == b.target
                        && a.build == b.build
                }),
            "Result identity differs from the frozen run"
        );
        ensure!(
            state.batches.len() == batches.len()
                && state.batches.iter().zip(&batches).all(|(a, b)| {
                    a.target == b.target
                        && a.profile == b.profile
                        && a.members == b.members
                        && a.remaining.iter().all(|m| b.members.contains(m))
                }),
            "Stored work is outside the frozen selection"
        );
        Ok((store, state))
    }

    pub fn save(&self, state: &State) -> Result<()> {
        atomic(&self.dir, "checkpoint.json", state)
    }

    fn resource(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            id.len() <= 128
                && id.starts_with(|ch: char| ch.is_ascii_alphanumeric())
                && id
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"._-".contains(&ch)),
            "Invalid resource ID"
        );
        Ok(self.dir.join(format!("resource-{id}")))
    }

    pub fn acquire(&self, state: &mut State, id: &str) -> Result<PathBuf> {
        let path = self.resource(id)?;
        if let Some(lease) = state.leases.get(id) {
            ensure!(!lease.held, "Resource {id} needs cleanup review");
            lease.verify(&path)?;
        } else {
            private_dir(&path)?;
            let metadata = path.symlink_metadata()?;
            state.leases.insert(
                id.to_owned(),
                Lease {
                    dev: metadata.dev(),
                    ino: metadata.ino(),
                    held: false,
                    users: vec![],
                },
            );
        }
        Ok(path)
    }

    pub fn release(&self, id: &str, lease: &Lease) -> Result<()> {
        ensure!(!lease.held, "Resource {id} needs cleanup review");
        let path = self.resource(id)?;
        if path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(());
        }
        lease.verify(&path)?;
        fs::remove_dir_all(path)?;
        Ok(())
    }
}

impl Lease {
    fn verify(&self, path: &Path) -> Result<()> {
        let md = path.symlink_metadata()?;
        ensure!(
            md.is_dir() && md.ino() == self.ino && md.dev() == self.dev,
            "Resource ownership changed"
        );
        Ok(())
    }
}

impl RunResult {
    pub(crate) fn event(
        &mut self,
        source: &str,
        row: Option<usize>,
        attempt: u32,
        step_id: &str,
        event: impl Into<String>,
        evidence: &str,
    ) {
        let sequence = self
            .events
            .iter()
            .rev()
            .find(|e| e.source == source)
            .map_or(1, |e| e.sequence + 1);
        let record = row.map(|i| &self.results[i]);
        self.events.push(Event {
            time: Utc::now(),
            source: source.into(),
            sequence,
            attempt,
            case_id: record.map(|r| r.case_id.clone()).unwrap_or_default(),
            variant_id: record.map(|r| r.variant_id.clone()).unwrap_or_default(),
            step_id: step_id.into(),
            event: event.into(),
            evidence: evidence.into(),
        });
    }

    pub(crate) fn terminal(&self) -> bool {
        matches!(self.state.as_str(), "completed" | "interrupted" | "stopped")
    }
}

/// Recover a saved result after a report or database write failed.
pub fn read_checkpoint(campaign: &Campaign, workspace: &Workspace) -> Result<RunResult> {
    Ok(Store::open(campaign, workspace)?.1.run)
}

/// Record one authenticated observation against an existing attempt, then
/// update the caller only after the new checkpoint is durable.
pub fn observe(
    campaign: &Campaign,
    workspace: &Workspace,
    result: &mut RunResult,
    observation: ManualObservation,
) -> Result<()> {
    *result = observe_batch(campaign, workspace, vec![observation], |current| {
        ensure!(
            result == current,
            "Run changed. Reload its completed result."
        );
        Ok(())
    })?;
    Ok(())
}

/// Validate the current report under the checkpoint lock. Apply the whole
/// batch to a private copy. A duplicate or invalid entry discards the copy.
pub fn observe_batch(
    campaign: &Campaign,
    workspace: &Workspace,
    observations: Vec<ManualObservation>,
    validate: impl FnOnce(&RunResult) -> Result<()>,
) -> Result<RunResult> {
    ensure!(
        !observations.is_empty(),
        "At least one observation required"
    );
    let (store, mut state) = Store::open(campaign, workspace)?;
    ensure!(
        state.run.terminal(),
        "Run changed. Reload its completed result."
    );
    validate(&state.run)?;
    for observation in observations {
        record_manual(campaign, &mut state.run, observation)?;
    }
    store.save(&state)?;
    Ok(state.run)
}

fn record_manual(
    campaign: &Campaign,
    run: &mut RunResult,
    observation: ManualObservation,
) -> Result<()> {
    let case = campaign
        .cases
        .iter()
        .find(|c| c.id == observation.case_id)
        .context("Unknown case")?;
    let index = run
        .results
        .iter()
        .position(|r| {
            r.case_id == observation.case_id
                && r.variant_id == observation.variant_id
                && r.target == observation.target
        })
        .context("Unknown assignment")?;
    let step = case
        .steps
        .iter()
        .find(|s| s.checks.iter().any(|c| c.id == observation.check_id))
        .context("Unknown check")?;
    run.results[index].observe(case, observation.clone())?;
    run.event(
        &observation.target,
        Some(index),
        observation.attempt,
        &step.id,
        format!(
            "Manual observation for {} by {}",
            observation.check_id, observation.observer
        ),
        "",
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Outcome::*,
        fixture::{campaign, observation},
    };
    use std::os::unix::fs::symlink;

    fn workspace() -> (tempfile::TempDir, Workspace) {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(PathBuf::new(), None, root.path().to_owned());
        (root, ws)
    }

    #[test]
    fn run_recovery_requires_the_original_plan_and_an_exclusive_owner() {
        let (_root, ws) = workspace();
        let mut campaign = campaign();
        let (store, state) = Store::create(&campaign, &ws).unwrap();
        assert!(Store::create(&campaign, &ws).is_err());
        assert!(Store::open(&campaign, &ws).is_err());
        // A concurrent fork can still hold a copy until the child's exec.
        let _inherited = store.lock.try_clone().unwrap();
        drop(store);
        assert_eq!(read_checkpoint(&campaign, &ws).unwrap(), state.run);
        campaign.test_revision.push('a');
        assert!(read_checkpoint(&campaign, &ws).is_err());
    }

    #[test]
    fn resource_is_private_and_an_impostor_survives_recovery() {
        let (root, ws) = workspace();
        let (store, mut state) = Store::create(&campaign(), &ws).unwrap();
        assert!(store.acquire(&mut state, "../outside").is_err());
        let scratch = store.acquire(&mut state, "tmp").unwrap();
        assert_eq!(scratch.metadata().unwrap().mode() & 0o777, 0o700);
        let other = root.path().join("other");
        fs::rename(&scratch, &other).unwrap();
        symlink(&other, &scratch).unwrap();
        assert!(store.release("tmp", &state.leases["tmp"]).is_err());
        assert!(other.exists() && scratch.is_symlink());
    }

    #[test]
    fn a_manual_verdict_is_durable_and_cannot_replace_an_earlier_one() {
        let (_root, ws) = workspace();
        let mut campaign = campaign();
        campaign.bindings.clear();
        campaign.cases[0].steps[1].checks[0].manual_by = "operator".into();
        let (store, mut state) = Store::create(&campaign, &ws).unwrap();
        state.run.state = "completed".into();
        store.save(&state).unwrap();
        drop(store);
        let mut stale = state.run.clone();
        observe(&campaign, &ws, &mut state.run, observation()).unwrap();
        assert_eq!(state.run.results[0].outcome, Passed);
        assert_eq!(read_checkpoint(&campaign, &ws).unwrap(), state.run);
        assert!(observe(&campaign, &ws, &mut stale, observation()).is_err());
        assert!(observe(&campaign, &ws, &mut state.run, observation()).is_err());
    }

    #[test]
    fn a_batch_records_every_target_once_or_keeps_the_original_checkpoint() {
        let (_root, ws) = workspace();
        let mut campaign = campaign();
        campaign.bindings.clear();
        campaign.cases[0].steps[1].checks[0].manual_by = "operator".into();
        let mut second = campaign.targets[0].clone();
        second.id = "second".into();
        campaign.targets.push(second);
        let (store, mut state) = Store::create(&campaign, &ws).unwrap();
        state.run.state = "completed".into();
        store.save(&state).unwrap();
        drop(store);

        let save = |items| {
            observe_batch(&campaign, &ws, items, |current| {
                assert_eq!(current, &state.run);
                Ok(())
            })
        };
        let mut other = observation();
        other.target = "second".into();
        other.actual = serde_json::json!(200);
        let mut wrong = other.clone();
        wrong.attempt += 1;
        for bad in [
            vec![],
            vec![observation(), observation()],
            vec![observation(), wrong],
        ] {
            assert!(save(bad).is_err());
            assert_eq!(read_checkpoint(&campaign, &ws).unwrap(), state.run);
        }
        let saved = save(vec![observation(), other]).unwrap();
        assert_eq!(saved.results[0].outcome, Passed);
        assert_eq!(saved.results[1].outcome, Failed);
        assert_eq!(saved.events.len(), state.run.events.len() + 2);
        assert_eq!(read_checkpoint(&campaign, &ws).unwrap(), saved);
    }
}
