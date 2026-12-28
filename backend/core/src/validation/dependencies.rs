use std::collections::BTreeMap;

use airstrike_model::TestCase;

use super::references;

/// Walk the graph iteratively. A valid chain can span the entire case list.
/// Source order does not constrain case dependency order.
pub(super) fn check(cases: &BTreeMap<&str, &TestCase>) -> Result<(), String> {
    let mut remaining = BTreeMap::new();
    let mut successors = BTreeMap::<&str, Vec<&str>>::new();
    let mut ready = Vec::new();
    for (&key, case) in cases {
        references("prerequisite", &case.requires, cases)
            .map_err(|e| format!("{e} in case '{key}'"))?;
        remaining.insert(key, case.requires.len());
        if case.requires.is_empty() {
            ready.push(key);
        }
        for parent in &case.requires {
            successors.entry(parent).or_default().push(key);
        }
    }
    while let Some(key) = ready.pop() {
        for &child in successors.get(key).into_iter().flatten() {
            let count = remaining.get_mut(child).expect("indexed successor");
            *count -= 1;
            if *count == 0 {
                ready.push(child);
            }
        }
    }
    if let Some((key, _)) = remaining.iter().find(|(_, n)| **n > 0) {
        return Err(format!("Case '{key}' is blocked by a dependency cycle"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::index;

    fn graph(nodes: &[(&str, &[&str])]) -> Result<(), String> {
        let cases: Vec<_> = nodes
            .iter()
            .map(|(key, deps)| TestCase {
                key: key.to_string(),
                requires: deps.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            })
            .collect();
        check(&index("case", &cases, 4096, |v| &v.key)?)
    }

    #[test]
    fn allow_shared_prerequisites_and_any_file_order() {
        graph(&[
            ("done", &["left", "right"]),
            ("right", &["start"]),
            ("start", &[]),
            ("left", &["start"]),
        ])
        .unwrap();
    }

    #[test]
    fn reject_missing_and_duplicate_edges_and_cycles() {
        assert!(
            graph(&[("a", &["missing"])])
                .unwrap_err()
                .contains("Unknown")
        );
        assert!(
            graph(&[("a", &["b", "b"]), ("b", &[])])
                .unwrap_err()
                .contains("Duplicate")
        );
        assert!(graph(&[("a", &["a"])]).unwrap_err().contains("cycle"));
        assert!(
            graph(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"])])
                .unwrap_err()
                .contains("cycle")
        );
    }
}
