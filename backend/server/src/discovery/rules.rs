//! Parse only policy bytes inside the grant. No Git process, hooks, global
//! configuration or parent directories participate in discovery.

use std::{fs::File, io, path::Path};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::filesystem;

const POLICIES: [&str; 4] = [
    ".gitignore",
    ".ignore",
    ".airstrikeignore",
    ".git/info/exclude",
];

pub(super) struct Layer([Option<Gitignore>; POLICIES.len()]);

impl Layer {
    pub(super) fn load(root: &File, dir: &Path, budget: &mut usize) -> io::Result<Self> {
        let mut matchers = [const { None }; POLICIES.len()];
        for (slot, name) in matchers.iter_mut().zip(POLICIES) {
            let local_exclude = name == ".git/info/exclude";
            if local_exclude && dir != Path::new(".") {
                continue;
            }
            let text = match filesystem::text(root, &dir.join(name), (*budget).min(64 * 1024)) {
                Ok(text) => text,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                // A linked worktree's .git file can point outside the grant.
                // Never read it or attempt to follow that pointer.
                Err(e) if local_exclude && e.kind() == io::ErrorKind::NotADirectory => continue,
                Err(e) => return Err(e),
            };
            *budget -= text.len();
            let mut builder = GitignoreBuilder::new(dir);
            for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
                if i >= 4096 || line.len() > 2048 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                builder
                    .add_line(None, line)
                    .map_err(|_| io::ErrorKind::InvalidData)?;
            }
            *slot = Some(builder.build().map_err(|_| io::ErrorKind::InvalidData)?);
        }
        Ok(Self(matchers))
    }
}

// Nested exceptions apply only within a single policy family. A project's
// negation must never re-include files an operator excluded locally.
pub(super) fn excluded(stack: &[Layer], path: &Path, directory: bool) -> bool {
    (0..POLICIES.len()).any(|kind| {
        stack
            .iter()
            .rev()
            .filter_map(|layer| layer.0[kind].as_ref())
            .map(|rules| rules.matched(path, directory))
            .find(|matched| !matched.is_none())
            .is_some_and(|matched| matched.is_ignore())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn nested_rules_cannot_override_separate_operator_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".git/info")).unwrap();
        fs::create_dir(root.join("app")).unwrap();
        fs::write(root.join(".gitignore"), "\u{feff}*.md\ncache/\n").unwrap();
        fs::write(root.join(".git/info/exclude"), "/app/local.rs").unwrap();
        fs::write(root.join(".airstrikeignore"), "/app/omit.md").unwrap();
        fs::write(
            root.join("app/.gitignore"),
            "!/public.md\n!omit.md\n!local.rs\n",
        )
        .unwrap();

        let grant = super::super::pin(root).unwrap();
        let mut budget = 1024;
        let stack = [
            Layer::load(&grant, Path::new("."), &mut budget).unwrap(),
            Layer::load(&grant, Path::new("app"), &mut budget).unwrap(),
        ];
        for path in [
            "app/private.md",
            "app/local.rs",
            "app/omit.md",
            "app/sub/public.md",
        ] {
            assert!(excluded(&stack, Path::new(path), false), "{path}");
        }
        assert!(!excluded(&stack, Path::new("app/public.md"), false));
        assert!(excluded(&stack, Path::new("app/cache"), true));
    }

    #[test]
    fn unsafe_or_unreadable_policy_blocks_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let grant = super::super::pin(dir.path()).unwrap();
        fs::write(dir.path().join(".ignore"), "some-path").unwrap();
        assert!(Layer::load(&grant, Path::new("."), &mut 2).is_err());
        symlink(".ignore", dir.path().join(".gitignore")).unwrap();
        assert!(Layer::load(&grant, Path::new("."), &mut 100).is_err());
    }
}
