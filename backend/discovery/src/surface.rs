//! Product declarations and static registrations. Keep the complete operation
//! index separate from private symbols that only explain how a task works.

use crate::{Inventory, Surface, Symbol};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod declarations;
mod manifest;
mod python;
mod rust;
mod ui;
mod web;

pub(crate) fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let digest = Sha256::digest(parts.join("\0").as_bytes());
    format!("{prefix}_{:.24}", format!("{digest:x}"))
}

pub(crate) fn brief(line: &str) -> String {
    let line = line.trim();
    if let Some((i, _)) = line.char_indices().nth(240) {
        format!("{}…", &line[..i])
    } else {
        line.to_owned()
    }
}

#[derive(Default)]
pub(crate) struct Calls(BTreeSet<(String, String, String)>);

impl Calls {
    pub(crate) fn index(&mut self, index: &mut Inventory, path: &str, lang: &str, text: &str) {
        self.index_filtered(index, path, lang, text, None);
    }

    pub(crate) fn index_filtered(
        &mut self,
        index: &mut Inventory,
        path: &str,
        lang: &str,
        text: &str,
        masked: Option<std::ops::Range<usize>>,
    ) {
        let mut file = Source {
            path,
            lines: text.lines().collect(),
            index,
            calls: self,
        };
        match lang {
            "toml" | "json" => manifest::inspect(&mut file, text),
            "rust" => rust::inspect(&mut file, text, masked),
            "python" => python::inspect(&mut file),
            "javascript" | "typescript" | "vue" | "svelte" => web::inspect(&mut file),
            "slint" | "qml" => ui::inspect(&mut file, text),
            "markup" => file.gap(1, "markup requires interface review"),
            _ => declarations::inspect(&mut file, lang, text),
        }
    }

    /// Resolve same-file declarations first. Cross-file edges require a unique
    /// matching declaration. Ambiguous references cannot prove a caller.
    pub(crate) fn finish(self, index: &mut Inventory) {
        ui::bindings(index);
        let ops = &mut index.surfaces;
        ops.sort_by(|a, b| {
            (&a.path, a.line, &a.kind, &a.name).cmp(&(&b.path, b.line, &b.kind, &b.name))
        });
        let mut seen = BTreeSet::new();
        ops.retain(|s| seen.insert(s.id.clone()));
        let mut by_symbol = BTreeMap::<_, Vec<usize>>::new();
        for (i, op) in ops.iter().enumerate() {
            if !op.symbol.is_empty() {
                by_symbol.entry(op.symbol.clone()).or_default().push(i);
            }
            if op.kind == "event" && op.path.ends_with(".slint") {
                for alias in &op.aliases {
                    by_symbol.entry(alias.clone()).or_default().push(i);
                }
            }
        }
        for (path, caller, target) in self.0 {
            let Some(targets) = by_symbol.get(&target) else {
                continue;
            };
            let local = targets.iter().any(|&i| ops[i].path == path);
            if !local && targets.iter().any(|&j| ops[j].path != ops[targets[0]].path) {
                continue;
            }
            let mut refs: Vec<_> = by_symbol
                .get(&caller)
                .into_iter()
                .flatten()
                .filter(|&&i| ops[i].path == path)
                .map(|&i| ops[i].id.clone())
                .collect();
            if refs.is_empty() {
                refs.push(format!("{path}#{caller}"));
            }
            for &i in targets {
                if !local || ops[i].path == path {
                    ops[i].callers.extend(refs.iter().cloned());
                }
            }
        }
        for op in ops {
            op.callers.sort();
            op.callers.dedup();
        }
    }
}

struct Source<'a> {
    path: &'a str,
    lines: Vec<&'a str>,
    index: &'a mut Inventory,
    calls: &'a mut Calls,
}

impl Source<'_> {
    fn symbol(&mut self, line: usize, kind: &str, name: &str) {
        self.index.symbols.push(Symbol {
            name: name.to_owned(),
            kind: kind.to_owned(),
            path: self.path.to_owned(),
            line,
        });
    }

    fn op(&mut self, line: usize, kind: &str, name: &str, symbol: &str, mut aliases: Vec<String>) {
        if name.is_empty() {
            return;
        }
        aliases.retain(|a| !a.is_empty() && a != name);
        aliases.sort();
        aliases.dedup();
        self.index.surfaces.push(Surface {
            id: stable_id("op", &[self.path, kind, name, symbol]),
            kind: kind.to_owned(),
            name: name.to_owned(),
            symbol: symbol.to_owned(),
            aliases,
            callers: Vec::new(),
            path: self.path.to_owned(),
            line,
            evidence: brief(
                self.lines
                    .get(line.saturating_sub(1))
                    .copied()
                    .unwrap_or_default(),
            ),
        });
    }

    fn call(&mut self, from: &str, to: &str) {
        if !from.is_empty() && !to.is_empty() && from != to {
            self.calls
                .0
                .insert((self.path.to_owned(), from.to_owned(), to.to_owned()));
        }
    }

    fn gap(&mut self, line: usize, issue: &str) {
        self.index.gap(self.path, format!("line {line}: {issue}"));
    }
}

/// Naming is a discovery hint. The assessment determines the public contract.
fn role(name: &str) -> Option<&'static str> {
    [
        (
            "command",
            &["Command", "Commands", "Cmd", "Subcommand", "Cli"][..],
        ),
        (
            "screen",
            &[
                "Screen", "Window", "Dialog", "View", "Page", "Panel", "Modal", "Tab",
            ],
        ),
        ("action", &["Action", "Actions", "Menu", "Intent"]),
        ("event", &["Event", "Events", "Message", "Msg", "Signal"]),
        ("job", &["Task", "Job", "Worker"]),
    ]
    .into_iter()
    .find(|(_, suffixes)| suffixes.iter().any(|s| name.ends_with(s)))
    .map(|(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(files: &[(&str, &str)]) -> Inventory {
        let mut calls = Calls::default();
        let mut index = Inventory::default();
        for (path, text) in files {
            calls.index(&mut index, path, "rust", text);
        }
        calls.finish(&mut index);
        assert!(index.gaps.is_empty(), "{:?}", index.gaps);
        index
    }

    fn op<'a>(index: &'a Inventory, name: &str) -> &'a Surface {
        index
            .surfaces
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing {name} in {:?}", index.surfaces))
    }

    #[test]
    fn rust_contracts_and_registry_entries_preserve_user_facing_names() {
        let source = r#"
#[derive(clap::Subcommand)]
enum Operation {
  #[command(name = "show", visible_aliases = ["ls", "list"])]
  ShowAll,
  GetItem,
}
#[derive(Parser)]
struct Args { #[arg(short = 'd', long)] data_dir: String }
enum AppEvent { Saved, Disconnected }
enum Screen { Browser, Edit }
pub trait Repository { fn save(&self); }
pub use repo::Store as Database;
#[get("/items")]
async fn items() {}
fn main() { handle(Operation::ShowAll); }
"#;
        let index = rust(&[("main.rs", source)]);
        assert_eq!(op(&index, "show").symbol, "Operation::ShowAll");
        assert_eq!(op(&index, "show").aliases, ["list", "ls"]);
        assert_eq!(op(&index, "show").callers, [op(&index, "main").id.as_str()]);
        assert_eq!(op(&index, "get-item").kind, "command");
        assert_eq!(op(&index, "--data-dir").aliases, ["-d"]);
        assert_eq!(op(&index, "AppEvent::Saved").kind, "event");
        assert_eq!(op(&index, "Screen::Browser").kind, "screen");
        assert_eq!(op(&index, "Repository::save").kind, "method");
        assert_eq!(op(&index, "Database").aliases, ["repo::Store"]);
        assert_eq!(op(&index, "GET /items").symbol, "items");
    }

    #[test]
    fn line_moves_preserve_operation_id_and_private_callers_stay_out_of_scope() {
        let source = r#"
pub struct Client;
impl Client {
    pub fn read(&self) {}
    pub fn inspect(&self) { self.read(); }
}
pub fn run() {}
fn helper() { run(); }
"#;
        let index = rust(&[("client.rs", source)]);
        let shifted = rust(&[("client.rs", &format!("\n\n{source}"))]);
        let read = op(&index, "Client::read");
        assert_eq!(read.id, op(&shifted, "Client::read").id);
        assert_eq!(read.line + 2, op(&shifted, "Client::read").line);
        assert_eq!(read.callers, [op(&index, "Client::inspect").id.as_str()]);
        assert_eq!(op(&index, "run").callers, ["client.rs#helper"]);
        assert!(index.symbols.iter().any(|s| s.name == "helper"));
        assert!(!index.surfaces.iter().any(|s| s.name == "helper"));
    }

    #[test]
    fn no_cross_file_edge_for_ambiguous_call_target() {
        let index = rust(&[
            ("a.rs", "pub fn read() {}"),
            ("b.rs", "pub fn read() {}"),
            ("c.rs", "pub fn entry() { read(); }"),
        ]);
        assert!(index.surfaces.iter().all(|s| s.callers.is_empty()));
    }
}
