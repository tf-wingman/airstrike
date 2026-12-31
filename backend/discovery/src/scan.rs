use crate::{Gap, Inventory, Options, SourceFile, paths, redact, surface::Calls};
use anyhow::{Context, Result, ensure};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustix::fs::{Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};

/// Index an authorized, immutable snapshot. Only local ignore rules apply.
/// Unavailable files stay visible as gaps. No product command is executed.
pub fn scan(root: &Path, options: &Options) -> Result<Inventory> {
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "expected snapshot directory"
    );
    let mut walker = Walker {
        root,
        options,
        scope: paths::ExecutionScope::new(options)?,
        rules: Vec::new(),
        remaining: options.max_total_bytes,
        reads: 0,
        calls: Calls::default(),
        cargo: Vec::new(),
        index: Inventory {
            blind: options.blind,
            ..Inventory::default()
        },
        withheld: BTreeMap::new(),
    };
    walker.directory("")?;
    let mut index = walker.index;
    index.files.sort_by(|a, b| a.path.cmp(&b.path));
    // Cargo can declare a command by file convention. Resolve it only
    // after path policy, filtering and file limits have selected the inputs.
    for (path, text) in walker.cargo {
        walker.calls.index(&mut index, &path, "toml", &text);
    }
    walker.calls.finish(&mut index);
    for (reason, count) in walker.withheld {
        index.gap(".", format!("{reason} ({count} entries)"));
    }
    Ok(index)
}

/// Read up to `radius` lines before and after a one-based line. The backend
/// must supply the stored index for this snapshot and assignment.
pub fn excerpt(
    root: &Path,
    index: &Inventory,
    path: &str,
    line: usize,
    radius: usize,
) -> Result<String> {
    let file = index
        .files
        .iter()
        .find(|f| f.path == path)
        .context("path outside assignment")?;
    ensure!(
        (1..=file.lines).contains(&line),
        "line outside indexed source"
    );
    let (_, language) = paths::classify(path).context("unsupported path")?;
    ensure!(
        !index.blind || !paths::withhold(path, paths::is_prose(path)),
        "path withheld"
    );
    let text = read(root, path, file.bytes)?;
    ensure!(fingerprint(&text) == file.digest, "snapshot changed");
    let first = line.saturating_sub(radius).max(1);
    let last = line.saturating_add(radius).min(file.lines);
    Ok(redact::filter(&text, language, index.blind)
        .text
        .lines()
        .skip(first - 1)
        .take(last - first + 1)
        .collect::<Vec<_>>()
        .join("\n"))
}

impl Inventory {
    pub(crate) fn gap(&mut self, path: &str, reason: impl Into<String>) {
        self.gaps.push(Gap {
            path: path.to_owned(),
            reason: reason.into(),
        });
    }
}

fn fingerprint(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

// Reopen each component relative to an already open directory. A replacement
// symlink cannot redirect an approved path during an excerpt request.
fn read(root: &Path, path: &str, limit: usize) -> Result<String> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let mut handle = open(root, flags | OFlags::DIRECTORY, Mode::empty())?;
    let mut segments = path.split('/').peekable();
    while let Some(part) = segments.next() {
        ensure!(
            !matches!(part, "" | "." | "..") && !part.contains('\\'),
            "invalid path"
        );
        let flags = if segments.peek().is_some() {
            flags | OFlags::DIRECTORY
        } else {
            flags
        };
        handle = openat(&handle, part, flags, Mode::empty())?;
    }
    let file = File::from(handle);
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.nlink() == 1 && metadata.len() <= limit as u64,
        "unsupported file or size"
    );
    let mut text = String::new();
    file.take((limit as u64).saturating_add(1))
        .read_to_string(&mut text)?;
    ensure!(
        text.len() <= limit && !text.contains('\0'),
        "binary or oversized file"
    );
    Ok(text)
}

struct Walker<'a> {
    root: &'a Path,
    options: &'a Options,
    scope: paths::ExecutionScope,
    rules: Vec<Gitignore>,
    remaining: usize,
    reads: usize,
    calls: Calls,
    cargo: Vec<(String, String)>,
    index: Inventory,
    withheld: BTreeMap<&'static str, usize>,
}

impl Walker<'_> {
    fn skip(&mut self, reason: &'static str) {
        // Omit sensitive names and blind test identities from all records.
        *self.withheld.entry(reason).or_default() += 1;
    }

    fn directory(&mut self, dir: &str) -> Result<()> {
        let mut entries =
            fs::read_dir(self.root.join(dir))?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        let mut builder = GitignoreBuilder::new(self.root.join(dir));
        let mut local = false;
        for name in [".gitignore", ".ignore"] {
            if entries.iter().any(|e| e.file_name() == name) {
                let rules = read(self.root, &join(dir, name), 1024 * 1024)?;
                for rule in rules.lines() {
                    builder.add_line(None, rule)?;
                }
                local = true;
            }
        }
        if local {
            self.rules.push(builder.build()?);
        }
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                self.skip("unusable paths");
                continue;
            };
            if name.contains('\\') || name.chars().any(char::is_control) {
                self.skip("unusable paths");
                continue;
            }
            let path = join(dir, &name);
            let Ok(filetype) = entry.file_type() else {
                self.skip("unreadable paths");
                continue;
            };
            let directory = filetype.is_dir();
            let ignored = self
                .rules
                .iter()
                .rev()
                .map(|rule| rule.matched(entry.path(), directory))
                .find(|m| !m.is_none())
                .is_some_and(|m| m.is_ignore());
            if ignored
                || self.scope.excluded(&path)
                || paths::omit(&name, directory)
                || (directory && !self.scope.may_enter(&path))
                || (!directory && paths::generated(&name))
                || (!directory && !self.scope.included(&path))
            {
                self.skip("outside file policy");
            } else if self.scope.withheld(&path, directory) {
                self.skip("blind pass exclusions");
            } else if directory {
                if self.directory(&path).is_err() {
                    self.index
                        .gap(&path, "cannot read directory or local ignore rules");
                }
            } else if !filetype.is_file() {
                self.index.gap(&path, "link or non-regular file");
            } else if let Ok(meta) = entry.metadata() {
                self.file(&path, meta.len());
            } else {
                self.index.gap(&path, "metadata unavailable");
            }
        }
        if local {
            self.rules.pop();
        }
        Ok(())
    }

    fn file(&mut self, path: &str, bytes: u64) {
        let Some((kind, language)) = paths::classify(path) else {
            self.index.gap(path, "unrecognized file type");
            return;
        };
        if bytes > self.options.max_file_bytes as u64 {
            self.index.gap(path, "file byte limit");
            return;
        }
        if self.reads >= self.options.max_files {
            self.index.gap(path, "file count limit");
            return;
        }
        if bytes > self.remaining as u64 {
            self.index.gap(path, "total byte limit");
            return;
        }
        self.reads += 1;
        self.remaining -= bytes as usize;
        let Ok(text) = read(self.root, path, bytes as usize) else {
            self.index
                .gap(path, "unreadable, linked, binary or invalid UTF-8");
            return;
        };
        let evidence = redact::filter(&text, language, self.options.blind);
        if evidence.masked_tests {
            self.index.gap(path, "embedded test context withheld");
        }
        if evidence.masked_secrets.is_some() {
            self.index.gap(path, "credential-like lines withheld");
        }
        crate::companions::inspect(&mut self.index, path, kind, &evidence.text);
        if !self.options.blind && matches!(kind, "test" | "source" | "script") {
            crate::existing::inspect(&mut self.index, path, language, &evidence.text);
        }
        if kind == "source"
            || (kind == "manifest" && matches!(language, "toml" | "json"))
            || matches!(
                path.rsplit('/').next(),
                Some("openapi.json" | "swagger.json")
            ) && kind == "configuration"
        {
            // Keep product enumeration independent even when suite access is allowed.
            let product = if self.options.blind {
                evidence
            } else {
                redact::filter(&text, language, true)
            };
            if path.rsplit('/').next() == Some("Cargo.toml") {
                self.cargo.push((path.to_owned(), product.text));
            } else {
                self.calls.index_filtered(
                    &mut self.index,
                    path,
                    language,
                    &product.text,
                    product.masked_secrets,
                );
            }
        }
        self.index.files.push(SourceFile {
            path: path.to_owned(),
            kind: kind.to_owned(),
            language: language.to_owned(),
            bytes: text.len(),
            lines: text.lines().count(),
            digest: fingerprint(&text),
        });
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn fixture(files: &[(&str, &str)]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for (path, contents) in files {
            let file = root.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, contents).unwrap();
        }
        root
    }

    #[test]
    fn explicitly_selected_product_specs_allow_only_prose_outside_test_paths() {
        let doc = "policy/SPECS/features/upload.md";
        let forbidden = [
            "policy/SPECS/cart.rb",
            "policy/SPECS/x.spec.ts",
            "policy/SPECS/tests/upload.md",
            "policy/SPECS/upload.test.md",
            "policy/SPECS/fixtures/sample.md",
            "policy/SPECS/credentials.md",
        ];
        let mut files = vec![(doc, "Max upload is 4 MB")];
        files.extend(forbidden.map(|path| (path, "unseen")));
        let root = fixture(&files);
        for include in [vec![], vec!["policy".into()], vec!["**".into()]] {
            let options = Options {
                include,
                ..Options::default()
            };
            assert!(scan(root.path(), &options).unwrap().files.is_empty());
            assert!(!paths::ExecutionScope::new(&options).unwrap().permits(doc));
        }
        for include in ["policy/SPECS", doc] {
            let options = Options {
                include: vec![include.into()],
                ..Options::default()
            };
            let scope = paths::ExecutionScope::new(&options).unwrap();
            assert!(scope.permits(doc));
            assert!(forbidden.iter().all(|p| !scope.permits(p)));
            let index = scan(root.path(), &options).unwrap();
            assert_eq!(index.files.len(), 1);
            assert_eq!(index.files[0].kind, "documentation");
            assert!(
                excerpt(root.path(), &index, doc, 1, 0)
                    .unwrap()
                    .contains("4 MB")
            );
        }
    }

    #[test]
    fn separate_passes_enforce_path_scope_and_local_ignore_rules() {
        let root = fixture(&[
            (".gitignore", "*.local.rs\nignored/\n"),
            ("src/.gitignore", "!keep.local.rs\n"),
            ("src/keep.local.rs", "pub fn keep() {}"),
            ("src/drop.local.rs", "unseen"),
            ("src/private/code.rs", "unseen"),
            ("src/ignored/a.rs", "unseen"),
            ("other/code.rs", "unseen"),
            ("src/.env", "unseen"),
            ("src/credentials.json", "unseen"),
            ("src/fixtures/value.json", "unseen"),
            ("src/foo.spec.ts", "unseen"),
            ("src/test_secret.py", "unseen"),
            ("src/main.rs", "pub fn run() {}"),
            (".github/workflows/build.yml", "unseen"),
        ]);
        let mut options = Options {
            include: vec!["src".into(), ".github/**".into()],
            exclude: vec!["src/private".into()],
            ..Options::default()
        };
        let blind = scan(root.path(), &options).unwrap();
        let paths: Vec<_> = blind.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["src/keep.local.rs", "src/main.rs"]);
        assert!(excerpt(root.path(), &blind, "src/test_secret.py", 1, 0).is_err());
        let json = serde_json::to_string(&blind).unwrap();
        assert!(!json.contains("test_secret"));
        options.blind = false;
        let full = scan(root.path(), &options).unwrap();
        assert_eq!(full.files.len(), 6);
        assert!(full.files.iter().any(|f| f.kind == "ci"));
        assert!(
            !serde_json::to_string(&full)
                .unwrap()
                .contains("credentials.json")
        );
    }

    #[test]
    fn excerpt_masks_inline_tests_and_credentials_and_rejects_stale_files() {
        let source = "pub fn read() {}\n#[test] fn hidden() {}\nconst API_KEY: &str = \"sensitive\";\npub fn write() {}\n";
        let root = fixture(&[("lib.rs", source)]);
        let index = scan(root.path(), &Options::default()).unwrap();
        let full = excerpt(root.path(), &index, "lib.rs", 1, usize::MAX).unwrap();
        assert!(!full.contains("hidden"));
        assert!(!full.contains("sensitive"));
        assert_eq!(
            excerpt(root.path(), &index, "lib.rs", 4, 0).unwrap(),
            "pub fn write() {}"
        );
        assert!(excerpt(root.path(), &index, "lib.rs", 0, 0).is_err());
        fs::write(root.path().join("lib.rs"), source.replace("read", "xxxx")).unwrap();
        assert!(excerpt(root.path(), &index, "lib.rs", 1, 0).is_err());
    }

    #[test]
    fn a_masked_rust_expression_keeps_top_level_declarations_and_the_parse_gap() {
        let root = fixture(&[(
            "lib.rs",
            r#"pub fn load() {
    let token = "sensitive"
        .to_owned();
}
// pub fn commented() {}
#[test] fn hidden() {}
pub async fn save() {}
"#,
        )]);
        let index = scan(root.path(), &Options::default()).unwrap();
        let entries: Vec<_> = index
            .surfaces
            .iter()
            .map(|s| (s.symbol.as_str(), s.line))
            .collect();
        assert_eq!(entries, [("load", 1), ("save", 7)]);
        assert!(
            index
                .gaps
                .iter()
                .any(|g| g.reason.contains("could not be parsed"))
        );
        let saved = serde_json::to_string(&index).unwrap();
        assert!(!saved.contains("sensitive") && !saved.contains("hidden"));
    }

    #[test]
    fn a_masked_delimiter_keeps_only_complete_rust_declarations() {
        for body in [
            "fn private() { let token = \"placeholder\";\n    pub fn nested() {}\n}",
            "fn private() {\n    pub fn nested() {}\n    let token = \"placeholder\"; }",
        ] {
            let source = format!(
                r##"pub fn read() {{}}
{body}
#[test] fn hidden() {{}}
const EXAMPLE: &str = r#"
pub fn quoted() {{}}
"#;
/*
pub fn commented() {{}}
*/
pub fn save() {{}}
"##
            );
            let root = fixture(&[("lib.rs", &source)]);
            let index = scan(root.path(), &Options::default()).unwrap();
            let symbols: Vec<_> = index
                .symbols
                .iter()
                .map(|s| (s.name.as_str(), s.line))
                .collect();
            assert_eq!(symbols, [("read", 1), ("save", 12)]);
            assert_eq!(index.surfaces.len(), 2);
            assert!(
                index
                    .gaps
                    .iter()
                    .any(|g| g.reason.contains("could not be parsed"))
            );
            let excerpt = excerpt(root.path(), &index, "lib.rs", 1, usize::MAX).unwrap();
            let saved = serde_json::to_string(&index).unwrap();
            for hidden in ["placeholder", "hidden"] {
                assert!(!excerpt.contains(hidden) && !saved.contains(hidden));
            }
        }
    }

    #[test]
    fn a_masked_handler_cannot_transfer_its_route_to_the_next_function() {
        let root = fixture(&[(
            "lib.rs",
            "#[get(\"/unrelated\")]\nfn masked() { let token = \"placeholder\";\n}\npub fn save() {}",
        )]);
        let index = scan(root.path(), &Options::default()).unwrap();
        assert!(index.surfaces.iter().all(|s| s.kind != "route"));
        assert!(
            index
                .gaps
                .iter()
                .any(|g| g.reason.contains("could not be parsed"))
        );
    }

    #[test]
    fn never_follow_links_even_when_a_parent_is_replaced_after_indexing() {
        let root = fixture(&[("src/code.py", "print('hi')")]);
        symlink("src/code.py", root.path().join("alias.py")).unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        assert_eq!(index.files.len(), 1);
        assert!(index.gaps.iter().any(|g| g.path == "alias.py"));
        fs::rename(root.path().join("src"), root.path().join("moved")).unwrap();
        symlink("moved", root.path().join("src")).unwrap();
        assert!(excerpt(root.path(), &index, "src/code.py", 1, 0).is_err());
    }

    #[test]
    fn outside_trees_and_hard_links_cannot_supply_source_evidence() {
        let root = fixture(&[
            ("src/ok.rs", "pub fn visible() {}"),
            ("tests/hidden.rs", "pub fn hidden() {}"),
            ("outside/.gitignore", "\0"),
        ]);
        fs::hard_link(
            root.path().join("tests/hidden.rs"),
            root.path().join("src/alias.rs"),
        )
        .unwrap();
        for include in ["src", "src/**/*.rs", "**/ok.rs"] {
            let options = Options {
                include: vec![include.into()],
                ..Options::default()
            };
            let index = scan(root.path(), &options).unwrap();
            assert_eq!(index.files.len(), 1);
            assert_eq!(index.files[0].path, "src/ok.rs");
            assert!(excerpt(root.path(), &index, "src/alias.rs", 1, 0).is_err());
            if include.starts_with("src") {
                assert!(!serde_json::to_string(&index).unwrap().contains("outside/"));
                assert!(!index.gaps.iter().any(|g| g.path == "outside"));
            }
        }
    }

    #[test]
    fn limits_keep_unexamined_paths_and_order_is_repeatable() {
        let root = fixture(&[
            ("d.py", "abc"),
            ("a.py", "oversize"),
            ("b.py", "abc"),
            ("c.py", "ab"),
        ]);
        let mut options = Options {
            max_total_bytes: 4,
            max_file_bytes: 3,
            ..Options::default()
        };
        let first = scan(root.path(), &options).unwrap();
        assert_eq!(first.files.len(), 1);
        assert_eq!(first.files[0].path, "b.py");
        assert_eq!(first.gaps.len(), 3);
        let again = scan(root.path(), &options).unwrap();
        assert_eq!(
            serde_json::to_value(first).unwrap(),
            serde_json::to_value(again).unwrap()
        );
        options.max_files = 0;
        let limited = scan(root.path(), &options).unwrap();
        assert!(limited.files.is_empty());
        assert!(
            limited
                .gaps
                .iter()
                .any(|g| g.path == "c.py" && g.reason.contains("count"))
        );
        options.include.push("../outside".into());
        assert!(scan(root.path(), &options).is_err());
    }
}
