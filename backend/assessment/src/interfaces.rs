//! Resolve operation IDs and select interface evidence from the source index.
use crate::Operation;
use airstrike_discovery::{Inventory, Surface};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

fn spellings(item: &Surface) -> impl Iterator<Item = &str> {
    item.symbol
        .split([':', '.'])
        .chain(
            item.evidence
                .split(|c: char| !c.is_alphanumeric() && c != '_'),
        )
        .filter(|name| !name.is_empty())
}

/// Resolve the assessment's opaque IDs before asking which interface can
/// expose a failure. Only the assigned declarations establish provenance.
pub fn declarations(ops: &[&Operation], inventory: &Inventory) -> Value {
    fn receiver(item: &Surface) -> Option<(&str, &str)> {
        let owner = item
            .symbol
            .rsplit_once("::")
            .or_else(|| item.symbol.rsplit_once('.'))?
            .0;
        (item.kind == "method").then_some((item.path.as_str(), owner))
    }
    fn record(item: &Surface) -> Value {
        json!({
            "id":item.id, "kind":item.kind, "path":item.path, "line":item.line,
            "symbol":item.symbol, "declaration":item.evidence, "name":item.name,
            "aliases":item.aliases, "callers":item.callers
        })
    }
    let ids: BTreeSet<_> = ops.iter().flat_map(|op| &op.surface_ids).collect();
    let mut linked = Vec::new();
    let mut owners = BTreeSet::new();
    let mut names = BTreeSet::new();
    for item in inventory.surfaces.iter().filter(|s| ids.contains(&s.id)) {
        linked.push(record(item));
        owners.extend(receiver(item));
        if item.kind == "type" {
            owners.insert((item.path.as_str(), item.symbol.as_str()));
        }
        names.extend(spellings(item));
    }
    // A receiver method or re-export can point to a usable interface.
    // Keep these hints separate. Similar names alone cannot prove a link.
    let related = inventory.surfaces.iter().filter(|item| {
        !ids.contains(&item.id)
            && (receiver(item).is_some_and(|r| owners.contains(&r))
                || (item.kind == "export"
                    && !item.name.is_empty()
                    && names.contains(item.name.as_str())))
    });
    let mut candidates = related.peekable();
    let hints = candidates.by_ref().take(16).map(record).collect::<Vec<_>>();
    json!({ "assigned":linked, "related":hints, "more_related":candidates.peek().is_some() })
}

/// Add the assigned declarations and a small set of context lines. A saved
/// surface ID selects records from the fresh index. It cannot supply a path.
pub fn add_entrypoints<'a>(
    index: &'a Inventory,
    ids: &BTreeSet<&String>,
    command: bool,
    anchors: &mut BTreeMap<&'a str, BTreeSet<usize>>,
) {
    let mut callers = BTreeSet::new();
    let mut names = BTreeSet::new();
    for item in index.surfaces.iter().filter(|s| ids.contains(&s.id)) {
        anchors.entry(&item.path).or_default().insert(item.line);
        callers.extend(item.callers.iter().map(String::as_str));
        names.extend(spellings(item));
    }
    if command {
        add_command(index, ids, anchors);
    }

    // Scanner links use a surface ID for a public caller or path#symbol
    // for an internal caller. Follow just one hop.
    let private: BTreeSet<_> = callers
        .iter()
        .filter_map(|id| id.rsplit_once('#'))
        .collect();
    let public_calls = index
        .surfaces
        .iter()
        .filter(|s| callers.contains(s.id.as_str()))
        .map(|s| (&s.path, s.line));
    let private_calls = index
        .symbols
        .iter()
        .filter(|s| private.contains(&(s.path.as_str(), s.name.as_str())))
        .map(|s| (&s.path, s.line));
    for (path, line) in public_calls.chain(private_calls).take(4) {
        anchors.entry(path).or_default().insert(line);
    }

    // A bare type name shared by different packages would be misleading.
    let mut types = BTreeMap::new();
    for symbol in &index.symbols {
        let name = symbol.name.rsplit([':', '.']).next().unwrap_or_default();
        if matches!(
            symbol.kind.as_str(),
            "struct" | "enum" | "class" | "interface" | "trait" | "type"
        ) && names.contains(name)
        {
            types
                .entry(name)
                .and_modify(|s| *s = None)
                .or_insert(Some(symbol));
        }
    }
    for symbol in types.into_values().flatten().take(4) {
        anchors.entry(&symbol.path).or_default().insert(symbol.line);
    }

    // Caller and signature evidence may introduce another package.
    let entrypoints: Vec<_> = index
        .files
        .iter()
        .filter(|file| {
            let path = Path::new(&file.path);
            let dir = path.parent().unwrap_or(Path::new(""));
            (file.kind == "manifest"
                || matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some("main.rs" | "lib.rs" | "__init__.py" | "index.ts" | "main.py")
                ))
                && anchors.keys().any(|name| Path::new(name).starts_with(dir))
        })
        .take(12)
        .collect();
    for file in entrypoints {
        anchors.entry(&file.path).or_default().insert(1);
    }
}

// A command's contract may be cited in a library while its spelling and
// argument handling live in a separate package. Include explicit assignments
// together. Otherwise present a small set of alternatives without picking one.
fn add_command<'a>(
    index: &'a Inventory,
    ids: &BTreeSet<&String>,
    anchors: &mut BTreeMap<&'a str, BTreeSet<usize>>,
) {
    let manifests: BTreeSet<_> = index
        .files
        .iter()
        .filter(|f| f.kind == "manifest")
        .map(|f| f.path.as_str())
        .collect();
    let commands: Vec<_> = index
        .surfaces
        .iter()
        .filter(|s| s.kind == "command" && manifests.contains(s.path.as_str()))
        .collect();
    let explicit = commands.iter().any(|s| ids.contains(&s.id));
    if !explicit && commands.len() > 4 {
        return;
    }
    for command in commands
        .into_iter()
        .filter(|s| !explicit || ids.contains(&s.id))
    {
        command_sources(index, command, anchors);
    }
}

fn command_sources<'a>(
    index: &'a Inventory,
    command: &'a Surface,
    anchors: &mut BTreeMap<&'a str, BTreeSet<usize>>,
) {
    anchors
        .entry(&command.path)
        .or_default()
        .insert(command.line);
    let dir = Path::new(&command.path).parent().unwrap_or(Path::new(""));
    let target = Path::new(&command.symbol);
    if target.is_absolute()
        || target
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return;
    }
    let entry = dir.join(target);
    let Some(file) = index.files.iter().find(|f| Path::new(&f.path) == entry) else {
        return;
    };
    anchors.entry(&file.path).or_default().insert(1);
    for symbol in index
        .symbols
        .iter()
        .filter(|s| {
            let path = Path::new(&s.path);
            path.parent() == entry.parent()
                && (path == entry
                    || matches!(
                        path.file_stem().and_then(|p| p.to_str()),
                        Some("cli" | "args" | "options")
                    ))
                && matches!(
                    s.name.as_str(),
                    "main" | "run" | "help" | "usage" | "parse" | "parse_args"
                )
        })
        .take(6)
    {
        anchors.entry(&symbol.path).or_default().insert(symbol.line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_discovery::{Options, scan};
    use std::fs;

    #[test]
    fn resolve_assigned_declarations_and_label_related_interfaces_as_hints() {
        let function = |id: &str, symbol: &str, path: &str| Surface {
            id: id.into(),
            symbol: symbol.into(),
            path: path.into(),
            kind: "method".into(),
            ..Surface::default()
        };
        let inventory = Inventory {
            surfaces: vec![
                Surface {
                    name: "Check editing".into(),
                    aliases: vec!["editable".into()],
                    callers: vec!["view".into()],
                    evidence: "pub fn can_edit(&self, actor: &User) -> bool".into(),
                    ..function("edit", "Document::can_edit", "doc.rs")
                },
                function("read", "Document::can_read", "doc.rs"),
                function("unrelated", "Document::delete", "other/doc.rs"),
                Surface {
                    kind: "export".into(),
                    name: "User".into(),
                    ..function("user", "auth::User", "lib.rs")
                },
            ],
            ..Inventory::default()
        };
        let op = Operation {
            surface_ids: vec!["edit".into()],
            ..Default::default()
        };
        let context = declarations(&[&op], &inventory);
        assert_eq!(context["assigned"].as_array().unwrap().len(), 1);
        assert_eq!(
            context["assigned"][0]["declaration"],
            inventory.surfaces[0].evidence
        );
        assert_eq!(context["assigned"][0]["name"], "Check editing");
        assert_eq!(context["assigned"][0]["aliases"], json!(["editable"]));
        assert_eq!(context["assigned"][0]["callers"], json!(["view"]));
        assert_eq!(context["related"][0]["id"], "read");
        assert_eq!(context["related"][1]["id"], "user");
        assert_eq!(context["more_related"], false);
        assert!(!context.to_string().contains("unrelated"));
        assert_eq!(declarations(&[], &inventory)["related"], json!([]));
    }

    #[test]
    fn match_only_authorized_callers_and_unambiguous_types() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = 'copy'")?;
        fs::write(dir.join("lib.rs"), "mod a;")?;
        fs::write(
            dir.join("actions.rs"),
            concat!(
                "#[cfg(test)] mod tests { fn hidden() { save(); } }\n",
                "pub fn save(item: Note, style: Style) {}\n",
                "fn internal() { save(); }\n",
                "pub fn submit() { save(); }\n",
                "pub fn indirect() { submit(); }\n",
            ),
        )?;
        fs::write(
            dir.join("types.rs"),
            "pub struct Note;\npub enum Style {}\npub struct NoteSuffix;",
        )?;
        fs::write(dir.join("other.rs"), "pub enum Style {}")?;
        fs::create_dir(dir.join("other"))?;
        fs::write(dir.join("other/lib.rs"), "pub struct Unrelated;")?;
        let index = scan(dir, &Options::default())?;
        let save = index.surfaces.iter().find(|s| s.symbol == "save").unwrap();
        let mut anchors = BTreeMap::from([("types.rs", BTreeSet::from([3]))]);
        add_entrypoints(&index, &BTreeSet::from([&save.id]), false, &mut anchors);
        assert_eq!(anchors["actions.rs"], BTreeSet::from([2, 3, 4]));
        assert_eq!(anchors["types.rs"], BTreeSet::from([1, 3]));
        assert_eq!(anchors["lib.rs"], BTreeSet::from([1]));
        assert_eq!(anchors["Cargo.toml"], BTreeSet::from([1]));
        assert_eq!(anchors.len(), 4);
        let section = crate::evidence::extract(dir, &index, "actions.rs", &[2], 800)?;
        assert!(section.lines[&2].contains("item: Note"));
        assert!(!section.lines.contains_key(&1));
        Ok(())
    }

    #[test]
    fn include_command_candidates_across_packages_and_prefer_assigned_commands()
    -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let bin = root.path().join("tools");
        fs::create_dir_all(bin.join("src"))?;
        let manifest = "[[bin]]\nname = 'show'\npath = 'src/main.rs'\n";
        fs::write(bin.join("Cargo.toml"), manifest)?;
        fs::write(
            bin.join("src/main.rs"),
            "mod cli;\nfn main() { cli::run(); }",
        )?;
        fs::write(bin.join("src/cli.rs"), "fn help() {}\npub fn run() {}")?;
        fs::write(bin.join("src/unrelated.rs"), "fn help() {}")?;
        fs::write(root.path().join("lib.rs"), "pub fn show() {}")?;
        let index = scan(root.path(), &Options::default())?;
        let mut anchors = BTreeMap::from([("lib.rs", BTreeSet::from([1]))]);
        add_entrypoints(&index, &BTreeSet::new(), false, &mut anchors);
        assert_eq!(anchors.len(), 1);
        add_entrypoints(&index, &BTreeSet::new(), true, &mut anchors);
        assert_eq!(anchors["tools/src/main.rs"], BTreeSet::from([1, 2]));
        assert_eq!(anchors["tools/src/cli.rs"], BTreeSet::from([1, 2]));
        assert!(anchors.contains_key("tools/Cargo.toml"));
        assert_eq!(anchors.len(), 4);

        fs::write(
            bin.join("Cargo.toml"),
            format!("{manifest}[[bin]]\nname = 'other'\npath = '../lib.rs'"),
        )?;
        let index = scan(root.path(), &Options::default())?;
        let mut anchors = BTreeMap::new();
        add_command(&index, &BTreeSet::new(), &mut anchors);
        assert!(anchors.contains_key("tools/src/cli.rs"));
        assert!(!anchors.contains_key("lib.rs"));
        let commands: Vec<_> = index
            .surfaces
            .iter()
            .filter(|s| s.kind == "command")
            .collect();
        assert_eq!(commands.len(), 2);
        anchors.clear();
        add_command(
            &index,
            &commands.iter().map(|s| &s.id).collect(),
            &mut anchors,
        );
        assert!(anchors.contains_key("tools/src/cli.rs"));
        assert_eq!(anchors["tools/Cargo.toml"], BTreeSet::from([2, 5]));
        for s in commands {
            anchors.clear();
            add_command(&index, &BTreeSet::from([&s.id]), &mut anchors);
            assert_eq!(anchors.contains_key("tools/src/cli.rs"), s.name == "show");
            assert!(!anchors.contains_key("lib.rs"));
        }
        Ok(())
    }
}
