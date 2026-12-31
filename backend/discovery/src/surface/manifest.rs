//! Public entry points from package manifests, Cargo conventions and API descriptions.

use super::Source;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub(super) fn inspect(file: &mut Source<'_>, text: &str) {
    let name = file.path.rsplit('/').next().unwrap_or_default();
    match name {
        "Cargo.toml" | "pyproject.toml" => {
            let Ok(manifest) = toml::from_str::<toml::Table>(text) else {
                file.gap(1, "manifest unreadable after filtering");
                return;
            };
            if name == "Cargo.toml" {
                cargo(file, &manifest);
            } else {
                for table in [
                    &["project", "scripts"][..],
                    &["project", "gui-scripts"],
                    &["tool", "poetry", "scripts"],
                ] {
                    let entries = table
                        .iter()
                        .try_fold(&manifest, |value, key| value.get(*key)?.as_table());
                    for (name, target) in entries.into_iter().flatten() {
                        let target = target
                            .as_str()
                            .or_else(|| target.get("reference")?.as_str());
                        declared(file, "command", name, target.unwrap_or_default(), name);
                    }
                }
            }
        }
        "package.json" | "openapi.json" | "swagger.json" => {
            let Ok(doc) = serde_json::from_str::<Value>(text) else {
                file.gap(1, "JSON manifest unreadable after filtering");
                return;
            };
            if name == "package.json" {
                match &doc["bin"] {
                    Value::String(path) => {
                        if let Some(name) = doc["name"].as_str().and_then(|n| n.rsplit('/').next())
                        {
                            declared(file, "command", name, path, path);
                        } else {
                            file.gap(1, "package command name unavailable");
                        }
                    }
                    Value::Object(bins) => {
                        for (name, target) in bins {
                            declared(
                                file,
                                "command",
                                name,
                                target.as_str().unwrap_or_default(),
                                name,
                            );
                        }
                    }
                    _ => {}
                }
            } else {
                for (path, methods) in doc["paths"].as_object().into_iter().flatten() {
                    for (verb, op) in methods.as_object().into_iter().flatten() {
                        if matches!(
                            verb.as_str(),
                            "get"
                                | "post"
                                | "put"
                                | "patch"
                                | "delete"
                                | "head"
                                | "options"
                                | "trace"
                        ) {
                            let route = format!("{} {path}", verb.to_uppercase());
                            let label = op["operationId"].as_str().unwrap_or_default();
                            declared(file, "route", &route, label, path);
                        } else if verb == "$ref" {
                            file.gap(1, "referenced path definition requires inspection");
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn cargo(file: &mut Source<'_>, manifest: &toml::Table) {
    let package = manifest.get("package");
    let field = |key: &str| package.and_then(|p| p.get(key));
    let package_name = field("name").and_then(toml::Value::as_str);
    // The 2015 edition disables automatic discovery with an explicit bin
    // and can use src/main.rs for an otherwise unmatched binary name.
    let legacy = field("edition").is_none_or(|e| e.as_str() == Some("2015"));
    let bins = manifest.get("bin").and_then(toml::Value::as_array);
    let auto = field("autobins")
        .and_then(toml::Value::as_bool)
        .unwrap_or(!legacy || bins.is_none_or(Vec::is_empty));

    let dir = file.path.trim_end_matches("Cargo.toml");
    let src = format!("{dir}src/");
    let files = &file.index.files;
    let first = files.partition_point(|f| f.path < src);
    let mut candidates = BTreeMap::<String, Vec<String>>::new();
    for f in files[first..]
        .iter()
        .take_while(|f| f.path.starts_with(&src))
    {
        if !matches!(f.kind.as_str(), "source" | "manifest") {
            continue;
        }
        let path = &f.path[dir.len()..];
        let name = if path == "src/main.rs" {
            package_name
        } else {
            path.strip_prefix("src/bin/")
                .and_then(|bin| {
                    bin.strip_suffix("/main.rs")
                        .or_else(|| bin.strip_suffix(".rs"))
                })
                .filter(|name| !name.contains('/') && !name.starts_with('.'))
        };
        if let Some(name) = name {
            candidates
                .entry(name.to_owned())
                .or_default()
                .push(path.to_owned());
        }
    }
    let main = package_name
        .and_then(|n| candidates.get(n))
        .is_some_and(|paths| paths.iter().any(|path| path == "src/main.rs"));
    let mut used = BTreeSet::new();
    for bin in bins.into_iter().flatten() {
        let Some(name) = bin.get("name").and_then(toml::Value::as_str) else {
            file.gap(1, "unnamed binary target");
            continue;
        };
        let defaults = candidates.remove(name).unwrap_or_default();
        let path = match (
            bin.get("path").and_then(toml::Value::as_str),
            defaults.as_slice(),
        ) {
            (Some(path), _) => path,
            (None, [path]) => path,
            (None, []) if legacy && main => "src/main.rs",
            _ => {
                file.gap(1, &format!("no unique indexed path for binary {name}"));
                ""
            }
        };
        declared(file, "command", name, path, name);
        used.insert(PathBuf::from(path.trim_start_matches("./")));
    }
    if let Some(package) = package_name.filter(|_| auto) {
        for (name, mut paths) in candidates {
            paths.retain(|p| !used.contains(Path::new(p)));
            match paths.as_slice() {
                [] => (),
                [path] => declared(file, "command", &name, path, package),
                _ => file.gap(1, &format!("ambiguous binary target {name}")),
            }
        }
    }
}

fn declared(file: &mut Source<'_>, kind: &str, name: &str, symbol: &str, token: &str) {
    let line = file
        .lines
        .iter()
        .position(|s| s.contains(token))
        .unwrap_or_default()
        + 1;
    file.op(line, kind, name, symbol, vec![]);
}

#[cfg(test)]
mod tests {
    use crate::{Options, scan};
    use std::{collections::BTreeMap, fs};

    fn binaries(extra: &str, files: &[&str]) -> (BTreeMap<String, String>, Vec<crate::Gap>) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("tools");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            format!("[package]\nname='notes'\n{extra}"),
        )
        .unwrap();
        for path in files {
            let source = dir.join(path);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::write(source, "fn main() {}").unwrap();
        }
        let index = scan(
            root.path(),
            &Options {
                exclude: vec!["tools/src/bin/hidden.rs".into()],
                ..Options::default()
            },
        )
        .unwrap();
        let commands = index
            .surfaces
            .into_iter()
            .filter(|s| s.kind == "command")
            .map(|s| {
                assert_eq!(s.path, "tools/Cargo.toml");
                (s.name, s.symbol)
            })
            .collect();
        (commands, index.gaps)
    }

    #[test]
    fn cargo_commands_respect_package_scope_and_explicit_names() {
        let files = &[
            "src/main.rs",
            "src/bin/print.rs",
            "src/bin/edit/main.rs",
            "src/bin/hidden.rs",
            "src/bin/edit/other.rs",
        ];
        let (commands, _) = binaries("", files);
        assert_eq!(commands.len(), 3);
        assert_eq!(commands["notes"], "src/main.rs");
        assert_eq!(commands["print"], "src/bin/print.rs");
        assert_eq!(commands["edit"], "src/bin/edit/main.rs");
        let (commands, _) = binaries(
            "edition='2024'\n[[bin]]\nname='read'\npath='./src/main.rs'\n[[bin]]\nname='edit'",
            files,
        );
        assert_eq!(commands.len(), 3);
        assert_eq!(commands["read"], "./src/main.rs");
        assert_eq!(commands["edit"], "src/bin/edit/main.rs");
        assert_eq!(commands["print"], "src/bin/print.rs");
    }

    #[test]
    fn explicit_bins_can_use_conventions_with_auto_discovery_disabled() {
        let files = &["src/main.rs", "src/bin/print.rs"];
        let (commands, _) = binaries(
            "edition='2024'\nautobins=false\n[[bin]]\nname='print'",
            files,
        );
        assert_eq!(commands.len(), 1);
        assert_eq!(commands["print"], "src/bin/print.rs");
        let (legacy, _) = binaries("[[bin]]\nname='read'", files);
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy["read"], "src/main.rs");
        let (commands, gaps) = binaries("", &["src/bin/print.rs", "src/bin/print/main.rs"]);
        assert!(commands.is_empty());
        assert!(
            gaps.iter()
                .any(|g| g.reason.contains("ambiguous binary target"))
        );
    }

    #[test]
    fn manifest_entries_retain_command_names_and_declared_targets() {
        let root = tempfile::tempdir().unwrap();
        for (path, contents) in [
            (
                "Cargo.toml",
                "[[bin]]\nname = 'show-notes'\npath = 'src/cmd.rs'",
            ),
            (
                "pyproject.toml",
                "[project.scripts]\nedit = 'app.editor:run'",
            ),
            (
                "package.json",
                r#"{"bin":{"publish":"bin/main.js"},"scripts":{"build":"compile"}}"#,
            ),
            (
                "openapi.json",
                r#"{"paths":{"/entries":{"post":{"operationId":"insert"}}}}"#,
            ),
        ] {
            fs::write(root.path().join(path), contents).unwrap();
        }
        let index = scan(root.path(), &Options::default()).unwrap();
        let ops: Vec<_> = index
            .surfaces
            .iter()
            .map(|s| (s.name.as_str(), s.symbol.as_str()))
            .collect();
        assert_eq!(
            ops,
            [
                ("show-notes", "src/cmd.rs"),
                ("POST /entries", "insert"),
                ("publish", "bin/main.js"),
                ("edit", "app.editor:run")
            ]
        );
    }
}
