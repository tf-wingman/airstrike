//! Read bounded project context from operator-approved sources.
//!
//! Each grant pins a directory handle at startup. A Target's editable source
//! locator and revision are display metadata and confer no filesystem access.

use std::{collections::BTreeMap, fs::File, path::PathBuf, sync::Arc};

use anyhow::{Result, ensure};
use uuid::Uuid;

#[cfg(target_os = "linux")]
mod excerpt;
#[cfg(target_os = "linux")]
mod filesystem;
#[cfg(target_os = "linux")]
mod inventory;
#[cfg(target_os = "linux")]
mod rules;
#[cfg(target_os = "linux")]
mod selection;
#[cfg(target_os = "linux")]
mod snapshot;

#[derive(Clone, Default)]
pub struct Sources(Arc<BTreeMap<Uuid, File>>);

impl Sources {
    pub fn new(roots: BTreeMap<Uuid, PathBuf>) -> Result<Self> {
        let mut grants = BTreeMap::new();
        for (&target, path) in &roots {
            ensure!(
                !target.is_nil()
                    && path.is_absolute()
                    && path.parent().is_some()
                    && !path
                        .components()
                        .any(|c| c == std::path::Component::ParentDir),
                "A source grant needs a Target ID and an absolute project directory"
            );
            ensure!(
                !roots
                    .iter()
                    .any(|(other, p)| *other != target && path.starts_with(p)),
                "Target source grants cannot overlap"
            );
            grants.insert(target, pin(path)?);
        }
        #[cfg(target_os = "linux")]
        verify_distinct(&grants)?;
        Ok(Self(Arc::new(grants)))
    }

    pub fn contains(&self, target: Uuid) -> bool {
        self.0.contains_key(&target)
    }

    /// Call only after checking current Target membership and the provider's
    /// source grant. Pass the result to the Agent as untrusted data.
    pub async fn context(&self, target: &airstrike_model::Target) -> Result<String, String> {
        let Some(root) = self.0.get(&target.id) else {
            return Ok(String::new());
        };
        if target.archived {
            return Err("Archived Targets cannot read project sources".into());
        }
        #[cfg(target_os = "linux")]
        {
            use tokio::sync::Semaphore;

            static SCANS: Semaphore = Semaphore::const_new(4);
            const UNAVAILABLE: &str = "Cannot inspect the approved project and its ignore rules";
            let permit = SCANS.acquire().await.map_err(|_| UNAVAILABLE)?;
            let root = root.try_clone().map_err(|_| UNAVAILABLE)?;
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                snapshot::render(&root)
            })
            .await
            .map_err(|_| UNAVAILABLE)?
            .map_err(|_| UNAVAILABLE.into())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = root;
            Err("Local project discovery is unavailable on this platform".into())
        }
    }
}

// Bind mounts can give the same directory two unrelated absolute names.
#[cfg(target_os = "linux")]
fn verify_distinct(grants: &BTreeMap<Uuid, File>) -> Result<()> {
    use std::{collections::BTreeSet, os::unix::fs::MetadataExt};

    let mut identities = BTreeSet::new();
    for dir in grants.values() {
        let stat = dir.metadata()?;
        ensure!(
            identities.insert((stat.dev(), stat.ino())),
            "Two Target source grants identify the same directory"
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn pin(path: &std::path::Path) -> Result<File> {
    use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};

    let fd = openat2(
        CWD,
        path,
        OFlags::CLOEXEC | OFlags::RDONLY | OFlags::DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map_err(|_| {
        anyhow::anyhow!("Cannot open the approved project directory without following links")
    })?;
    Ok(File::from(fd))
}

#[cfg(not(target_os = "linux"))]
fn pin(_: &std::path::Path) -> Result<File> {
    anyhow::bail!("Project discovery requires Linux with openat2 support")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn grants_belong_only_to_the_configured_target() {
        let temp = tempfile::tempdir().unwrap();
        let target = Uuid::now_v7();
        let sources = Sources::new(BTreeMap::from([(target, temp.path().into())])).unwrap();
        assert!(sources.clone().contains(target));
        assert!(!sources.contains(Uuid::now_v7()));
        assert!(!Sources::default().contains(target));
    }

    #[test]
    fn two_handles_to_one_directory_cannot_authorize_different_targets() {
        let root = tempfile::tempdir().unwrap();
        let grants = BTreeMap::from([
            (Uuid::now_v7(), pin(root.path()).unwrap()),
            (Uuid::now_v7(), pin(root.path()).unwrap()),
        ]);
        assert!(verify_distinct(&grants).is_err());
    }

    #[test]
    fn reject_cross_target_nesting_and_path_indirection() {
        let temp = tempfile::tempdir().unwrap();
        let nested = temp.path().join("project");
        let alias = temp.path().join("alias");
        fs::create_dir(&nested).unwrap();
        symlink(&nested, &alias).unwrap();

        for root in [
            alias,
            nested.join("../project"),
            PathBuf::from("."),
            PathBuf::from("/"),
        ] {
            assert!(Sources::new(BTreeMap::from([(Uuid::now_v7(), root)])).is_err());
        }
        assert!(
            Sources::new(BTreeMap::from([
                (Uuid::now_v7(), temp.path().into()),
                (Uuid::now_v7(), nested),
            ]))
            .is_err()
        );
    }
}
