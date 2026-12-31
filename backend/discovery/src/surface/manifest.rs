//! Public entry points declared in package manifests and API descriptions.

use super::Source;
use serde_json::Value;

pub(super) fn inspect(file: &mut Source<'_>, text: &str) {
    let name = file.path.rsplit('/').next().unwrap_or_default();
    match name {
        "Cargo.toml" | "pyproject.toml" => {
            let Ok(manifest) = toml::from_str::<toml::Table>(text) else {
                file.gap(1, "manifest unreadable after filtering");
                return;
            };
            if name == "Cargo.toml" {
                let bins = manifest.get("bin").and_then(toml::Value::as_array);
                for bin in bins.into_iter().flatten() {
                    let Some(name) = bin.get("name").and_then(toml::Value::as_str) else {
                        file.gap(1, "unnamed binary target");
                        continue;
                    };
                    let path = bin
                        .get("path")
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default();
                    declared(file, "command", name, path, name);
                }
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
    use std::fs;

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
