//! A worker can ask for the definition of a symbol in its excerpts. The
//! backend resolves every location from a newly scanned, blind snapshot.
use crate::evidence::{Extract, sample};
use airstrike_discovery::Inventory;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub const READ_LIMIT: usize = 4;

/// Offer references to definitions without forwarding unrelated source.
pub fn related(index: &Inventory, excerpts: &[Extract]) -> BTreeMap<String, String> {
    let names: BTreeSet<_> = excerpts
        .iter()
        .flat_map(|f| f.lines.values())
        .flat_map(|line| {
            line.split(|c: char| !c.is_alphanumeric() && c != '_')
                .filter(|name| name.len() >= 4)
        })
        .collect();
    let definitions = index
        .symbols
        .iter()
        .filter(|s| {
            let local = s.name.rsplit([':', '.']).next().unwrap_or_default();
            names.contains(local)
                && !excerpts
                    .iter()
                    .any(|file| file.path == s.path && file.lines.contains_key(&s.line))
        })
        .map(|s| (format!("{}:{}", s.path, s.line), s.name.clone()));
    // A partial body is already in scope, even for short names like run.
    // Leave room for definitions in other files.
    excerpts
        .iter()
        .flat_map(|file| {
            file.continuations
                .iter()
                .map(|(n, name)| (format!("{}:{n}", file.path), format!("{name} (continued)")))
        })
        .take(48)
        .chain(definitions)
        .take(96)
        .collect()
}

/// An arbitrary path or a plausible line not offered in this assignment
/// cannot trigger a read. A partial response preserves the original evidence.
pub fn requested(
    root: &Path,
    index: &Inventory,
    available: &BTreeMap<String, String>,
    requests: &[String],
) -> Vec<Extract> {
    if !index.blind {
        return vec![];
    }
    let mut by_file = BTreeMap::<&str, Vec<usize>>::new();
    for key in requests.iter().take(READ_LIMIT) {
        if available.contains_key(key)
            && let Some((path, line)) = key.rsplit_once(':')
            && let Ok(n) = line.parse()
        {
            by_file.entry(path).or_default().push(n);
        }
    }
    by_file
        .into_iter()
        .filter_map(|(path, anchors)| {
            sample(root, index, path, &anchors, 8192, true)
                .ok()
                .filter(|f| !f.lines.is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::extract;
    use airstrike_discovery::{Options, Symbol, scan};
    use std::fs;

    #[test]
    fn the_next_read_reaches_the_return_after_a_long_preamble() {
        let root = tempfile::tempdir().unwrap();
        let source = format!(
            "{}def save_item():\n{}    return commit()\n",
            "# Package documentation\n".repeat(300),
            "    item = take_next_item()\n".repeat(150),
        );
        fs::write(root.path().join("storage.py"), source).unwrap();
        fs::write(root.path().join("app.py"), "save_item()").unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let first = extract(root.path(), &index, "app.py", &[1], 160).unwrap();
        let offered = related(&index, &[first]);
        let extra = requested(root.path(), &index, &offered, &["storage.py:301".into()]);
        assert!(extra[0].partial);
        assert_eq!(extra[0].lines[&301], "def save_item():");
        assert_eq!(extra[0].lines[&452].trim(), "return commit()");
    }

    #[test]
    fn a_visible_declaration_can_still_need_the_rest_of_its_body() {
        let root = tempfile::tempdir().unwrap();
        let source = format!(
            "def ready():\n    return True\n\ndef run():\n{}    return finish()\n",
            "    item = take_next_item()\n".repeat(155),
        );
        fs::write(root.path().join("main.py"), source).unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let first = extract(root.path(), &index, "main.py", &[1, 4], 160).unwrap();
        assert!(first.partial && first.lines.contains_key(&4));
        let next = first.lines.last_key_value().unwrap().0 + 1;
        let key = format!("main.py:{next}");
        let offered = related(&index, &[first]);
        assert_eq!(offered.len(), 1);
        assert!(offered[&key].contains("run"));
        let extra = requested(root.path(), &index, &offered, &[key]);
        assert_eq!(extra[0].lines[&160].trim(), "return finish()");
        let whole = extract(root.path(), &index, "main.py", &[4], 8192).unwrap();
        assert!(related(&index, &[whole]).is_empty());
    }

    #[test]
    fn only_offered_definitions_expand_the_blind_context() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("main.py"),
            "def main(): return commit_change()",
        )
        .unwrap();
        fs::write(
            root.path().join("storage.py"),
            "def commit_change(): return True",
        )
        .unwrap();
        fs::write(
            root.path().join("other.py"),
            "def unrelated(): return False",
        )
        .unwrap();
        fs::write(
            root.path().join("test_store.py"),
            "def test_save(): assert False",
        )
        .unwrap();
        let mut index = scan(root.path(), &Options::default()).unwrap();
        index.symbols = vec![
            Symbol {
                name: "commit_change".into(),
                path: "storage.py".into(),
                kind: "function".into(),
                line: 1,
            },
            Symbol {
                name: "unrelated".into(),
                path: "other.py".into(),
                kind: "function".into(),
                line: 1,
            },
        ];
        let first = extract(root.path(), &index, "main.py", &[1], 1024).unwrap();
        let offered = related(&index, &[first]);
        assert_eq!(offered.len(), 1);
        let requests = [
            "other.py:1",
            "storage.py:1",
            "test_store.py:1",
            "unavailable:2",
        ]
        .map(String::from);
        let results = requested(root.path(), &index, &offered, &requests);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].path, "storage.py");
        index.blind = false;
        assert!(requested(root.path(), &index, &offered, &requests).is_empty());
    }
}
