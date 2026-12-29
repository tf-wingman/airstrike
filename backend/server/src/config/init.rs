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

/// Prepare a separate non-admin credential for review by the operator. The
/// principal gains no access until the operator installs its public record.
pub fn issue_token(path: &Path, name: &str) -> Result<(PathBuf, String)> {
    let config = Config::read(path)?;
    config.check_paths(path)?;
    let parent = private_directory(path.parent().context("Specify a configuration file")?)?;
    let (record, token) = Principal::issue(name.trim().to_owned(), false);
    super::Auth::new(std::slice::from_ref(&record))?;
    let destination = parent.join(format!("token-{}", record.id));
    let entry = format!("[[principals]]\n{}", toml::to_string_pretty(&record)?);
    publish(&destination, &format!("{token}\n"))?;
    Ok((destination, entry))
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
        database_url: None,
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
    fn first_target_can_be_appended_to_a_fresh_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config/server.toml");
        initialize(&path, &dir.path().join("data"), None).unwrap();
        let initial = fs::read_to_string(&path).unwrap();
        let id = uuid::Uuid::new_v4();
        fs::write(&path, format!("{initial}\n[[targets]]\nid = '{id}'\n")).unwrap();
        let config = Config::read(&path).unwrap();
        assert_eq!(config.targets.len(), 1);
        assert_eq!(config.targets[0].id, id);
        assert!(!config.targets[0].auto_investigate);
    }

    #[test]
    fn additional_login_needs_explicit_installation_and_preserves_first_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config/server.toml");
        let initial = initialize(&path, &dir.path().join("data"), None).unwrap();
        let original = fs::read(&initial).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        assert!(issue_token(&path, " \t").is_err());
        assert!(issue_token(&path, "Name\n[workers]").is_err());
        let (file, entry) = issue_token(&path, " Reviewer ").unwrap();
        let secret = fs::read_to_string(file).unwrap();
        assert!(!entry.contains(secret.trim()));
        assert_eq!(original, fs::read(initial).unwrap());
        assert_eq!(before, fs::read_to_string(&path).unwrap());
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            format!("Bearer {}", secret.trim()).parse().unwrap(),
        );
        let old = Config::read(&path).unwrap();
        assert!(
            Auth::new(&old.principals)
                .unwrap()
                .identify(&headers)
                .is_none()
        );
        fs::write(&path, format!("{before}\n{entry}")).unwrap();
        let added = Config::read(&path).unwrap();
        let me = Auth::new(&added.principals)
            .unwrap()
            .identify(&headers)
            .unwrap();
        assert_eq!(me.name, "Reviewer");
        assert!(!me.admin);
    }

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
