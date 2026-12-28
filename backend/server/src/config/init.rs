//! First-run initialization refuses to replace credentials, even after a crash.

use super::{Config, Principal, WorkerConfig, WorkerProfile};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// Mutable state belongs to one operator and stays outside source checkouts.
pub fn private_directory(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Use an absolute private directory");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    // Check before and after directory creation so even an empty subdirectory
    // is never added to a working tree by initialization.
    let outside_git = |dir: &Path| dir.ancestors().all(|p| !p.join(".git").exists());
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .context("Missing parent directory")?;
    ensure!(
        outside_git(&existing.canonicalize()?),
        "Private state cannot be stored in Git"
    );
    builder.recursive(true).create(path)?;
    let absolute = path.canonicalize()?;
    ensure!(
        absolute == path && outside_git(&absolute),
        "Use a private directory outside Git without symbolic links"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = absolute.metadata()?;
        ensure!(
            meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o077 == 0,
            "Private directories must be owned by the operator with mode 0700"
        );
    }
    Ok(absolute)
}

fn publish(path: &Path, data: &str) -> Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing parent directory")?)?;
    file.write_all(data.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .context("Cannot publish file without overwriting existing state")?;
    Ok(())
}

/// Write an operator profile and a separate first login token. The token never
/// appears in CLI output, the tracked example or the configuration itself.
pub fn initialize(path: &Path, data_dir: &Path, web_dir: Option<PathBuf>) -> Result<PathBuf> {
    let parent = private_directory(path.parent().context("Specify a configuration file")?)?;
    let token_path = parent.join("token");
    ensure!(
        token_path != path && !path.try_exists()? && !token_path.try_exists()?,
        "Configuration or token already exists. Initialization never replaces credentials."
    );
    let data_dir = private_directory(data_dir)?;
    let (principal, token) = Principal::issue("Local operator".into(), true);
    let config = Config {
        data_dir,
        web_dir: web_dir
            .map(|p| p.canonicalize())
            .transpose()
            .context("Web directory is missing")?,
        listen: "127.0.0.1:8484".parse()?,
        origins: vec![],
        principals: vec![principal],
        workers: vec![WorkerConfig {
            key: "local".into(),
            target_id: None,
            profile: WorkerProfile {
                identity: "local".into(),
                label: "Local Host".into(),
                ..Default::default()
            },
        }],
        targets: vec![],
    };
    config.validate()?;
    let serialized = toml::to_string_pretty(&config)?;
    publish(&token_path, &format!("{token}\n"))?;
    publish(path, &serialized)?;
    Ok(token_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Auth;
    use axum::http::{HeaderMap, header::AUTHORIZATION};

    #[test]
    fn initialize_once_with_private_token_and_no_external_capabilities() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config/operator.toml");
        let data = temp.path().join("state");
        let token_path = initialize(&path, &data, None).unwrap();
        let mut headers = HeaderMap::new();
        let raw = fs::read_to_string(&token_path).unwrap();
        headers.insert(
            AUTHORIZATION,
            format!("Bearer {}", raw.trim()).parse().unwrap(),
        );
        let config = Config::read(&path).unwrap();
        assert!(
            Auth::new(&config.principals)
                .unwrap()
                .identify(&headers)
                .unwrap()
                .admin
        );
        assert!(config.listen.ip().is_loopback());
        assert!(config.targets.is_empty());
        let worker = &config.workers[0].profile;
        assert!(
            worker.commands.is_empty()
                && worker.allowed_origins.is_empty()
                && !worker.allow_scripts
        );
        assert!(initialize(&path, &data, None).is_err());
        assert_eq!(fs::read_to_string(&token_path).unwrap(), raw);
    }

    #[test]
    fn never_place_token_or_data_in_a_checkout() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join(".git"), "gitdir: example").unwrap();
        let child = temp.path().join("private");
        assert!(private_directory(&child).is_err());
        assert!(!child.exists());
    }
}
