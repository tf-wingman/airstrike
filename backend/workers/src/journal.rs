//! Durable per-host intent and receipt store. A missing reply or an interrupted
//! worker never grants another delivery permission to launch the same effect.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use airstrike_model::digest;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{Invocation, Outcome};

const MAX_RECEIPT: u64 = 40 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Journal(PathBuf);

pub(crate) enum Delivery {
    Launch(Claim),
    Known(Outcome),
}

pub(crate) struct Claim {
    path: PathBuf,
    payload: String,
}

enum Check {
    Dispatch,
    Recovery,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    payload: String,
    checksum: String,
    outcome: Outcome,
}

impl Journal {
    pub(crate) fn new(root: &Path, identity: &str) -> Result<Self> {
        // Names are opaque even when an operator uses a host alias or serial.
        let dir = root.join("receipts").join(digest(identity));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        for path in [dir.parent().unwrap(), dir.as_path()] {
            let meta = fs::symlink_metadata(path)?;
            ensure!(meta.is_dir(), "Worker journal needs a private directory");
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                // SAFETY: geteuid has no preconditions.
                ensure!(
                    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
                    "Worker journal must be owner-only"
                );
                sync_dir(path.parent().unwrap())?;
            }
        }
        Ok(Self(dir))
    }

    fn claim(&self, req: &Invocation) -> Claim {
        let key = digest(&(req.target_id, req.attempt_id, &req.step_id));
        Claim {
            path: self.0.join(key),
            payload: digest(req),
        }
    }

    pub(crate) fn lookup(&self, req: &Invocation) -> Result<Option<Outcome>> {
        self.claim(req).lookup(Check::Recovery)
    }

    pub(crate) fn begin(&self, req: &Invocation) -> Result<Delivery> {
        let claim = self.claim(req);
        if let Some(known) = claim.lookup(Check::Dispatch)? {
            return Ok(Delivery::Known(known));
        }
        // Publish only complete, synced intents. Concurrent workers race on
        // an atomic link/rename with no replacement, never a check-then-write.
        if publish(
            &claim.path.with_extension("intent"),
            claim.payload.as_bytes(),
        )? {
            return Ok(Delivery::Launch(claim));
        }
        Ok(Delivery::Known(
            claim.lookup(Check::Dispatch)?.unwrap_or_else(|| {
                Outcome::uncertain("Dispatch intent unavailable. Reconcile before retrying")
            }),
        ))
    }
}

impl Claim {
    fn lookup(&self, check: Check) -> Result<Option<Outcome>> {
        let receipt = self.path.with_extension("receipt");
        let Some(payload) = read(&self.path.with_extension("intent"), 64)? else {
            ensure!(!receipt.try_exists()?, "Orphaned worker receipt");
            return Ok(None);
        };
        ensure!(
            payload.len() == 64 && payload.iter().all(u8::is_ascii_hexdigit),
            "Invalid worker intent"
        );
        if payload != self.payload.as_bytes() {
            // The conflicting delivery can be denied before launch. During
            // recovery the original operation may already have taken effect.
            ensure!(
                matches!(check, Check::Dispatch),
                "Conflicting worker receipt identity"
            );
            return Ok(Some(Outcome::blocked(
                "Step ID was already claimed by a different payload",
            )));
        }
        let Some(bytes) = read(&receipt, MAX_RECEIPT)? else {
            return Ok(Some(Outcome::uncertain(
                "Dispatch recorded without a final receipt. Reconcile before retrying",
            )));
        };
        let receipt: Receipt = serde_json::from_slice(&bytes)?;
        ensure!(
            receipt.payload == self.payload && receipt.checksum == digest(&receipt.outcome),
            "Worker receipt failed verification"
        );
        Ok(Some(receipt.outcome))
    }

    pub(crate) fn complete(self, outcome: Outcome) -> Result<Outcome> {
        let receipt = Receipt {
            payload: self.payload,
            checksum: digest(&outcome),
            outcome,
        };
        let bytes = serde_json::to_vec(&receipt)?;
        ensure!(
            bytes.len() as u64 <= MAX_RECEIPT,
            "Worker receipt too large"
        );
        ensure!(
            publish(&self.path.with_extension("receipt"), &bytes)?,
            "Duplicate final receipt"
        );
        Ok(receipt.outcome)
    }
}

fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match opts.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        file.metadata()?.is_file(),
        "Expected a regular worker journal entry"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Worker journal entry too large"
    );
    Ok(Some(bytes))
}

fn publish(path: &Path, contents: &[u8]) -> Result<bool> {
    let dir = path.parent().unwrap();
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(contents)?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(path) {
        Ok(_) => {
            sync_dir(dir)?;
            Ok(true)
        }
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn sync_dir(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutcomeState;
    use uuid::Uuid;

    fn request() -> Invocation {
        Invocation {
            target_id: Uuid::new_v4(),
            attempt_id: Uuid::new_v4(),
            step_id: "build".into(),
            inputs: vec![],
            task: airstrike_model::Task::default(),
            timeout_ms: 500,
        }
    }

    #[test]
    fn concurrent_deliveries_launch_once_and_survive_restart() {
        let temp = tempfile::tempdir().unwrap();
        let journal = Journal::new(temp.path(), "host").unwrap();
        let req = request();
        let deliveries = std::thread::scope(|scope| {
            (0..8)
                .map(|_| scope.spawn(|| journal.begin(&req).unwrap()))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|join| join.join().unwrap())
                .collect::<Vec<_>>()
        });
        let mut launches = Vec::new();
        for delivery in deliveries {
            match delivery {
                Delivery::Launch(claim) => launches.push(claim),
                Delivery::Known(result) => assert_eq!(result.state, OutcomeState::Uncertain),
            }
        }
        assert_eq!(launches.len(), 1);
        let result = Outcome::error("example");
        launches.pop().unwrap().complete(result.clone()).unwrap();
        let restarted = Journal::new(temp.path(), "host").unwrap();
        assert_eq!(restarted.lookup(&req).unwrap(), Some(result));
        let mut changed = req.clone();
        changed.timeout_ms += 1;
        assert!(restarted.lookup(&changed).is_err());
        assert!(matches!(
            restarted.begin(&changed).unwrap(),
            Delivery::Known(Outcome {
                state: OutcomeState::Blocked,
                ..
            })
        ));
        changed.step_id = "second".into();
        assert!(restarted.lookup(&changed).unwrap().is_none());
        assert!(
            Journal::new(temp.path(), "other")
                .unwrap()
                .lookup(&req)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn missing_and_tampered_receipts_never_grant_another_launch() {
        let temp = tempfile::tempdir().unwrap();
        let journal = Journal::new(temp.path(), "host").unwrap();
        let req = request();
        let Delivery::Launch(claim) = journal.begin(&req).unwrap() else {
            panic!()
        };
        let path = claim.path.clone();
        assert_eq!(
            journal.lookup(&req).unwrap().unwrap().state,
            OutcomeState::Uncertain
        );
        claim.complete(Outcome::completed()).unwrap();
        let receipt = path.with_extension("receipt");
        let mut value: Receipt = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        value.outcome.exit_code = Some(1);
        fs::write(receipt, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(journal.begin(&req).is_err());
        fs::remove_file(path.with_extension("intent")).unwrap();
        assert!(journal.begin(&req).is_err());
    }
}
