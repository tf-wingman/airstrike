//! Traverse a bounded, ordered subset. A directory that would exceed the
//! enumeration limit contributes no arbitrary filesystem-order prefix.

use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};

use rustix::fs::FileType;

use super::{filesystem, rules};

const MAX_ENTRIES: usize = 16_384;
const MAX_DEPTH: usize = 10;

#[derive(Default)]
pub(super) struct Inventory {
    pub files: Vec<PathBuf>,
    pub truncated: bool,
}

struct Walk<'a> {
    root: &'a File,
    stack: Vec<rules::Layer>,
    entries_left: usize,
    policy_bytes: usize,
    found: Inventory,
}

pub(super) fn scan(root: &File) -> io::Result<Inventory> {
    let mut walk = Walk {
        root,
        stack: Vec::new(),
        entries_left: MAX_ENTRIES,
        policy_bytes: 256 * 1024,
        found: Inventory::default(),
    };
    walk.visit(Path::new("."))?;
    Ok(walk.found)
}

impl Walk<'_> {
    fn visit(&mut self, dir: &Path) -> io::Result<()> {
        let mut paths = BTreeMap::new();
        for entry in filesystem::entries(self.root, dir)? {
            let entry = entry?;
            if self.entries_left == 0 {
                self.found.truncated = true;
                return Ok(());
            }
            self.entries_left -= 1;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            // Submodules and nested checkout roots need a separate grant.
            if name == ".git" && !self.stack.is_empty() {
                return Ok(());
            }
            let directory = match entry.file_type() {
                FileType::Directory => true,
                FileType::RegularFile => false,
                _ => continue,
            };
            if visible(name) {
                let path = if self.stack.is_empty() {
                    PathBuf::from(name)
                } else {
                    dir.join(name)
                };
                if path.as_os_str().len() <= 320 {
                    paths.insert(path, directory);
                } else {
                    self.found.truncated = true;
                }
            }
        }

        self.stack
            .push(rules::Layer::load(self.root, dir, &mut self.policy_bytes)?);
        for (path, directory) in paths {
            if rules::excluded(&self.stack, &path, directory) {
                continue;
            }
            if !directory {
                self.found.files.push(path);
            } else if self.stack.len() < MAX_DEPTH && self.entries_left > 0 {
                self.visit(&path)?;
            } else {
                self.found.truncated = true;
            }
        }
        self.stack.pop();
        Ok(())
    }
}

fn visible(name: &str) -> bool {
    if name.starts_with('.') || name.chars().any(|c| c.is_control() || c == '\\') {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "node_modules"
            | "vendor"
            | "target"
            | "dist"
            | "build"
            | "out"
            | "coverage"
            | "venv"
            | "env"
            | "logs"
            | "cache"
            | "tmp"
            | "__pycache__"
            | "generated"
            | "backup"
            | "backups"
    ) && ![
        "secret",
        "password",
        "passwd",
        "credential",
        "private",
        "token",
        "serviceaccount",
        "service-account",
        "api_key",
        "apikey",
        "id_rsa",
        "id_ed25519",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn inventory_skips_ignored_and_untrusted_trees_and_is_reproducible() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in [
            ".hidden",
            "node_modules",
            "ignored",
            "nested/.git",
            "src",
            "Credentials",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
            fs::write(root.join(path).join("file.rs"), "").unwrap();
        }
        fs::write(root.join("nested/README.md"), "").unwrap();
        fs::write(root.join(".gitignore"), "ignored/").unwrap();
        fs::write(root.join("src/.ignore"), "/file.rs").unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        fs::write(root.join("api-key-secret.json"), "").unwrap();
        symlink("src", root.join("link")).unwrap();
        let grant = super::super::pin(root).unwrap();
        let first = scan(&grant).unwrap();
        assert!(!first.truncated);
        assert_eq!(
            first.files,
            [PathBuf::from("README.md"), PathBuf::from("src/main.rs")]
        );
        assert_eq!(first.files, scan(&grant).unwrap().files);
    }

    #[test]
    fn depth_limit_reports_an_incomplete_inventory() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("level/".repeat(MAX_DEPTH + 1))).unwrap();
        let grant = super::super::pin(dir.path()).unwrap();
        assert!(scan(&grant).unwrap().truncated);
    }
}
