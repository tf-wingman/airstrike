//! One local operator per instance. Projects and decisions are scoped by account in PostgreSQL.
use crate::{Project, config::Config};
use airstrike_codex::Client;
use airstrike_executor::Target;
use airstrike_remote::AuthorizedRemote;
use anyhow::{Context, Result, ensure};
use sqlx::PgPool;
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tempfile::TempDir;
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub account_id: Uuid,
    pub user: String,
    pub codex: Client,
    pub targets: Vec<Target>,
    pub remote: BTreeMap<String, AuthorizedRemote>,
    pub scratch: PathBuf,
    pub(crate) workflows: crate::workflows::Registry,
    pub(crate) chat: crate::chat::Registry,
    pub(crate) runs: crate::runs::Registry,
    pub(crate) root: PathBuf,
    packages: Arc<BTreeMap<PathBuf, PathBuf>>,
    _private: Arc<TempDir>,
}

pub(crate) fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

impl App {
    pub async fn start(root: &Path, settings: Config) -> Result<Self> {
        let db = settings.connect().await?;
        Self::open(root, settings, db).await
    }

    #[cfg(test)]
    pub async fn fixture(root: &Path, db: PgPool) -> Result<Self> {
        let mut settings = Config::fixture()?;
        settings.scratch = root
            .parent()
            .context("Test root needs a parent")?
            .join(format!("scratch-{}", Uuid::now_v7()));
        Self::open(root, settings, db).await
    }

    async fn open(root: &Path, settings: Config, db: PgPool) -> Result<Self> {
        let root = root.canonicalize()?;
        let base = &settings.scratch;
        ensure!(
            !overlap(base, &root),
            "Use scratch space outside the AirStrike repository."
        );
        let first = base
            .ancestors()
            .find(|path| path.exists())
            .context("Invalid scratch directory")?;
        ensure!(
            first.canonicalize()? == first
                && base
                    .components()
                    .all(|c| !matches!(c, std::path::Component::ParentDir)),
            "Use a scratch path without links or parent traversal."
        );
        std::fs::create_dir_all(base).context("Cannot create the configured scratch directory")?;
        let base = base.canonicalize()?;
        ensure!(
            !overlap(&base, &root),
            "Use scratch space outside the AirStrike repository."
        );
        let private = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .prefix("session-")
            .tempdir_in(&base)?;
        let neutral = private.path().join("agents");
        let scratch = private.path().join("snapshots");
        std::fs::create_dir(&neutral)?;
        std::fs::create_dir(&scratch)?;
        let mut packages = BTreeMap::new();
        for package in &settings.packages {
            let path = package
                .directory
                .canonicalize()
                .context("Cannot open packages.directory")?;
            ensure!(
                path == package.directory
                    && path.is_dir()
                    && !overlap(&path, &root)
                    && !overlap(&path, &base)
                    && !overlap(&path, &package.tests),
                "Use an independent build directory for packages.directory."
            );
            packages.insert(package.tests.clone(), path);
        }

        let account_id = sqlx::query_scalar(
            "INSERT INTO workspace.account(name) VALUES($1)
            ON CONFLICT(name) DO UPDATE SET name=excluded.name RETURNING id",
        )
        .bind(&settings.user)
        .fetch_one(&db)
        .await?;
        let mut codex = Client::new(neutral)
            .workspace(&root)
            .transport(settings.transport.into());
        if let Some(seconds) = settings.codex_turn_timeout_secs {
            codex = codex.timeout(Duration::from_secs(seconds.get().into()));
        }
        Ok(Self {
            db,
            account_id,
            user: settings.user,
            codex,
            targets: settings.targets,
            remote: settings.remote,
            scratch,
            workflows: Default::default(),
            chat: Default::default(),
            runs: Default::default(),
            root,
            packages: Arc::new(packages),
            _private: Arc::new(private),
        })
    }

    pub fn package(&self, project: &Project) -> Option<PathBuf> {
        self.packages.get(project.repo.tests()).cloned()
    }

    pub(crate) fn scratch_root(&self) -> &Path {
        self._private.path().parent().unwrap()
    }

    pub(crate) fn reserved(&self, path: &Path) -> bool {
        overlap(&self.root, path)
            || overlap(self.scratch_root(), path)
            || self.packages.values().any(|package| overlap(path, package))
    }
}
