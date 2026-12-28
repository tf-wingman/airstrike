use airstrike_core::validation::valid_key;
use std::collections::{BTreeMap, BTreeSet};

/// Omission preserves a row. Each key can participate in at most one operation.
/// Keep positions stable so an Agent changing one item produces a small diff.
pub(super) fn merge<T: Clone>(
    current: &[T],
    changes: Vec<T>,
    remove: &[String],
    key: impl Fn(&T) -> &str,
    editable: impl Fn(&T) -> bool,
) -> Result<Vec<T>, String> {
    let positions: BTreeMap<_, _> = current
        .iter()
        .enumerate()
        .map(|(i, row)| (key(row), i))
        .collect();
    let mut seen = BTreeSet::new();
    for id in changes
        .iter()
        .map(&key)
        .chain(remove.iter().map(String::as_str))
    {
        if !valid_key(id) || !seen.insert(id) {
            return Err("An Agent supplied a malformed or repeated change key.".into());
        }
        if let Some(index) = positions.get(id)
            && !editable(&current[*index])
        {
            return Err("This entry is protected. Edit it directly in the Target.".into());
        }
    }
    let deleted: BTreeSet<_> = remove.iter().map(String::as_str).collect();
    if deleted.iter().any(|id| !positions.contains_key(id)) {
        return Err("An entry selected for removal does not exist.".into());
    }
    let mut next = current.to_vec();
    for row in changes {
        if let Some(&index) = positions.get(key(&row)) {
            next[index] = row;
        } else {
            next.push(row);
        }
    }
    next.retain(|row| !deleted.contains(key(row)));
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row = (&'static str, u32);

    const CURRENT: [Row; 4] = [("fixed", 1), ("change", 1), ("remove", 1), ("keep", 1)];

    fn apply(changes: Vec<Row>, remove: &[&str]) -> Result<Vec<Row>, String> {
        merge(
            &CURRENT,
            changes,
            &remove.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            |row| row.0,
            |row| row.0 != "fixed",
        )
    }

    #[test]
    fn stable_positions_and_explicit_removal() {
        let result = apply(vec![("new", 2), ("change", 2)], &["remove"]).unwrap();
        assert_eq!(
            result,
            [("fixed", 1), ("change", 2), ("keep", 1), ("new", 2)]
        );
        assert_eq!(apply(vec![], &[]).unwrap(), CURRENT);
    }

    #[test]
    fn conflicting_operations_and_protected_keys_reject_the_whole_patch() {
        assert!(apply(vec![("change", 3), ("fixed", 4)], &[]).is_err());
        assert!(apply(vec![], &["fixed"]).is_err());
        assert!(apply(vec![("new", 2), ("new", 3)], &[]).is_err());
        assert!(apply(vec![("change", 2)], &["change"]).is_err());
        assert!(apply(vec![], &["remove", "remove"]).is_err());
        assert!(apply(vec![], &["absent"]).is_err());
        assert!(apply(vec![("", 1)], &[]).is_err());
    }
}
