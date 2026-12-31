//! An external test crate has its own workspace. Start its offline dependency
//! resolution with the product lock, without changing either Git checkout.
use airstrike_executor::Campaign;
use airstrike_runner::Runner;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub(super) fn prepare(campaign: &Campaign, tests: &Path, source: &Path) -> io::Result<()> {
    if !campaign
        .targets
        .iter()
        .any(|t| t.runners.contains(&Runner::Cargo))
    {
        return Ok(());
    }
    let selected: BTreeSet<_> = campaign
        .selected
        .iter()
        .map(|s| (&s.case_id, &s.variant_id))
        .collect();
    let profiles: BTreeSet<_> = campaign
        .bindings
        .iter()
        .filter(|b| selected.contains(&(&b.case_id, &b.variant_id)))
        .map(|b| &b.profile_id)
        .collect();
    for profile in &campaign.profiles {
        if profile.runner != Runner::Cargo
            || !profiles.contains(&profile.id)
            || profile.validate().is_err()
        {
            continue;
        }
        if let Some(args) = profile
            .args
            .windows(2)
            .find(|pair| pair[0] == "--manifest-path")
        {
            seed(&tests.join(&args[1]), source)?;
        }
    }
    Ok(())
}

fn seed(manifest: &Path, source: &Path) -> io::Result<()> {
    let destination = manifest.with_file_name("Cargo.lock");
    if destination.try_exists()? || !manifest.is_file() {
        return Ok(());
    }
    // Invalid manifests belong to Cargo diagnostics for this profile.
    let Ok(text) = fs::read_to_string(manifest) else {
        return Ok(());
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return Ok(());
    };
    let opt_in = table
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("airstrike"))
        .and_then(|a| a.get("use-product-lock"));
    if opt_in.and_then(toml::Value::as_bool) != Some(true) {
        return Ok(());
    }
    let Some(deps) = table.get("dependencies").and_then(toml::Value::as_table) else {
        return Ok(());
    };
    let mut locks = deps
        .values()
        .filter_map(|d| d.get("path")?.as_str())
        .map(|path| product_lock(source, path));
    if let Some(Some(lock)) = locks.next()
        && locks.all(|other| other.as_ref() == Some(&lock))
    {
        fs::copy(lock, destination)?;
    }
    Ok(())
}

/// Search only the already authorized, link-free snapshot. A path supplied
/// by a test manifest cannot point the server at a host directory.
fn product_lock(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = Path::new(path).strip_prefix("/source").ok()?;
    if !relative
        .components()
        .all(|p| matches!(p, Component::Normal(_) | Component::CurDir))
        || !root.join(relative).join("Cargo.toml").is_file()
    {
        return None;
    }
    relative
        .ancestors()
        .map(|dir| root.join(dir).join("Cargo.lock"))
        .find(|file| file.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_only_an_unambiguous_product_lock_and_preserve_explicit_choices() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        for dir in ["", "app", "app/crates/example", "app/other"] {
            fs::create_dir_all(source.join(dir))?;
            fs::write(source.join(dir).join("Cargo.toml"), "")?;
        }
        fs::write(source.join("Cargo.lock"), "outer")?;
        fs::write(source.join("app/Cargo.lock"), "workspace")?;
        let manifest = temp.path().join("Cargo.toml");
        let lock = temp.path().join("Cargo.lock");
        fs::write(&manifest, [255])?;
        seed(&manifest, &source)?;
        assert!(!lock.exists());
        let content = r#"[package.metadata.airstrike]
use-product-lock = true
[dependencies]
example = { path = "/source/app/crates/example" }
other = { path = "/source/app/other" }
"#;
        fs::write(&manifest, content.replace("true", "false"))?;
        seed(&manifest, &source)?;
        assert!(!lock.exists());
        fs::write(&manifest, content.replace("/source/app/other", "/source/."))?;
        seed(&manifest, &source)?;
        assert!(!lock.exists());
        fs::write(&manifest, content)?;
        seed(&manifest, &source)?;
        assert_eq!(fs::read_to_string(&lock)?, "workspace");
        fs::write(&lock, "explicit")?;
        seed(&manifest, &source)?;
        assert_eq!(fs::read_to_string(&lock)?, "explicit");
        assert_eq!(
            fs::read_to_string(source.join("app/Cargo.lock"))?,
            "workspace"
        );
        assert!(product_lock(&source, "/source/..").is_none());
        assert!(product_lock(&source, "/elsewhere").is_none());
        assert_eq!(
            product_lock(&source, "/source/."),
            Some(source.join("Cargo.lock"))
        );
        Ok(())
    }
}
