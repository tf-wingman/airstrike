//! Validate the authored rows without generating a Cartesian product.

use std::collections::{BTreeMap, BTreeSet};

use airstrike_model::{Action, Behavior, SpecMatrix};

use super::{filters::Domains, index, limits, valid_key};

pub(super) fn check(
    matrices: &[SpecMatrix],
    domains: &Domains<'_>,
    actions: &BTreeMap<&str, &Action>,
    behaviors: &BTreeMap<&str, &Behavior>,
) -> Result<(), String> {
    index("matrix", matrices, limits::MATRICES, |m| &m.key)?;
    for matrix in matrices {
        columns(matrix, actions, behaviors)
            .and_then(|columns| variants(matrix, domains, columns))
            .map_err(|e| format!("{e} in matrix '{}'", matrix.key))?;
    }
    Ok(())
}

fn columns<'m>(
    matrix: &'m SpecMatrix,
    actions: &BTreeMap<&str, &Action>,
    behaviors: &BTreeMap<&str, &Behavior>,
) -> Result<BTreeSet<&'m str>, String> {
    if matrix.columns.len() > limits::MATRIX_COLUMNS {
        return Err(format!(
            "At most {} columns are supported",
            limits::MATRIX_COLUMNS
        ));
    }
    let mut columns = BTreeSet::new();
    let mut grouped = BTreeSet::new();
    let mut individual = BTreeSet::new();
    for (i, column) in matrix.columns.iter().enumerate() {
        match column.split_once(':') {
            Some(("action", key)) if valid_key(key) => {
                if !actions.contains_key(key) {
                    return Err(format!("Unknown action '{key}'"));
                }
                grouped.insert(key);
            }
            Some(("behavior", key)) if valid_key(key) => {
                let behavior = behaviors
                    .get(key)
                    .ok_or_else(|| format!("Unknown behavior '{key}'"))?;
                individual.insert(behavior.action.as_str());
            }
            _ => {
                return Err(format!(
                    "Expected action:<key> or behavior:<key> at column {}",
                    i + 1
                ));
            }
        }
        if !columns.insert(column.as_str()) {
            return Err(format!("Duplicate column '{column}'"));
        }
    }
    // Two distinct cells must never govern the same underlying requirement.
    if let Some(key) = grouped.intersection(&individual).next() {
        return Err(format!(
            "Action '{key}' overlaps one of its behavior columns"
        ));
    }
    Ok(columns)
}

fn variants(
    matrix: &SpecMatrix,
    domains: &Domains<'_>,
    columns: BTreeSet<&str>,
) -> Result<(), String> {
    if matrix.variants.len() > limits::MATRIX_VARIANTS {
        return Err(format!(
            "At most {} variants are supported",
            limits::MATRIX_VARIANTS
        ));
    }
    domains.check(&matrix.values)?;
    let mut axes = domains.axes(&matrix.dimensions)?;
    let subsets: Vec<(_, BTreeSet<_>)> = matrix
        .values
        .iter()
        .map(|(dim, values)| (dim.as_str(), values.iter().map(String::as_str).collect()))
        .collect();
    for (dim, values) in &subsets {
        *axes
            .get_mut(dim)
            .ok_or_else(|| format!("Subset for unused dimension '{dim}'"))? = values;
    }

    let mut seen = BTreeSet::new();
    for (i, row) in matrix.variants.iter().enumerate() {
        let n = i + 1;
        for (&dim, values) in &axes {
            let value = row
                .config
                .get(dim)
                .ok_or_else(|| format!("Missing dimension '{dim}' at variant {n}"))?;
            if !values.contains(value.as_str()) {
                return Err(format!("Value outside dimension '{dim}' at variant {n}"));
            }
        }
        if row.config.len() != axes.len() {
            return Err(format!("Unexpected dimension at variant {n}"));
        }
        if !seen.insert(&row.config) {
            return Err(format!("Duplicate configuration at variant {n}"));
        }
        // Missing entries are undecided. A tick without an applicable
        // expectation remains visible as a gap during planning.
        if row
            .cells
            .keys()
            .any(|column| !columns.contains(column.as_str()))
        {
            return Err(format!(
                "Cell references an undeclared column at variant {n}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::validate;
    use airstrike_model::{CellIntent, Definition, MatrixVariant};
    use serde_json::json;

    fn editing() -> Definition {
        serde_json::from_value(json!({
            "dimensions": [
                {"key":"os", "values":["linux","mac"]},
                {"key":"role", "values":["viewer","editor"]},
                {"key":"format", "values":["pdf","html"]}
            ],
            "actions": [{"key":"save"}, {"key":"open"}],
            "behaviors": [
                {"key":"denied","action":"save","expectation":"unspecified"},
                {"key":"unchanged","action":"save","expectation":"unspecified"}
            ],
            "matrices": [{
                "key":"editing",
                "dimensions":["role","os"],
                "values":{"role":["viewer"]},
                "columns":["action:open","behavior:denied","behavior:unchanged"],
                "variants":[
                    {"config":{"os":"linux","role":"viewer"},
                     "cells":{"action:open":"required","behavior:denied":"off"}},
                    {"config":{"os":"mac","role":"viewer"},
                     "cells":{"behavior:unchanged":"not_applicable"}}
                ]
            }]
        }))
        .unwrap()
    }

    fn reject(edit: impl FnOnce(&mut SpecMatrix), reason: &str) {
        let mut def = editing();
        edit(&mut def.matrices[0]);
        let err = validate(&def).unwrap_err();
        assert!(err.contains(reason) && err.contains("editing"), "{err}");
    }

    #[test]
    fn accepts_drafts_sparse_ticks_and_independent_views_on_the_same_variants() {
        let mut def = editing();
        let mut another = def.matrices[0].clone();
        another.key = "second".into();
        another.dimensions.reverse();
        another.variants[0].cells.clear();
        def.matrices.push(another);
        def.matrices.push(SpecMatrix {
            key: "empty".into(),
            ..Default::default()
        });
        validate(&def).unwrap();
        def.matrices[2].variants.push(MatrixVariant::default());
        validate(&def).unwrap();
        def.matrices[2].variants.push(MatrixVariant::default());
        assert!(
            validate(&def)
                .unwrap_err()
                .contains("Duplicate configuration")
        );
        def.matrices[2] = def.matrices[0].clone();
        assert!(validate(&def).unwrap_err().contains("Duplicate matrix key"));
    }

    #[test]
    fn require_known_non_overlapping_columns_regardless_of_order() {
        for (name, reason) in [
            ("open", "Expected action:"),
            ("case:save", "Expected action:"),
            ("action:save:extra", "Expected action:"),
            ("action:missing", "Unknown action"),
            ("behavior:absent", "Unknown behavior"),
            ("action:open", "Duplicate column"),
            ("behavior:denied", "Duplicate column"),
            ("action:save", "overlaps"),
        ] {
            reject(|m| m.columns.push(name.into()), reason);
        }
        reject(|m| m.columns.insert(0, "action:save".into()), "overlaps");
        reject(
            |m| {
                m.variants[1]
                    .cells
                    .insert("action:save".into(), CellIntent::Off);
            },
            "undeclared column at variant 2",
        );
    }

    #[test]
    fn restrict_rows_to_unique_combinations_of_the_exact_local_domains() {
        reject(|m| m.dimensions.push("os".into()), "Duplicate dimension");
        reject(|m| m.dimensions.push("unknown".into()), "Unknown dimension");
        reject(
            |m| {
                m.values.insert("format".into(), vec!["pdf".into()]);
            },
            "unused dimension",
        );
        for subset in [vec![], vec!["viewer", "viewer"], vec!["unknown"]] {
            reject(
                |m| {
                    m.values.insert(
                        "role".into(),
                        subset.into_iter().map(String::from).collect(),
                    );
                },
                "filter",
            );
        }
        reject(
            |m| {
                m.variants[1].config.remove("role");
            },
            "Missing dimension 'role'",
        );
        for (dim, value, reason) in [
            ("format", "html", "Unexpected dimension"),
            ("role", "editor", "outside dimension 'role'"),
            ("os", "unknown", "outside dimension 'os'"),
            ("os", "linux", "Duplicate configuration"),
        ] {
            reject(
                |m| {
                    m.variants[1].config.insert(dim.into(), value.into());
                },
                reason,
            );
        }
    }

    #[test]
    fn bound_in_memory_collections_before_walking_their_contents() {
        let def = Definition {
            matrices: vec![SpecMatrix::default(); limits::MATRICES + 1],
            ..Default::default()
        };
        assert!(validate(&def).unwrap_err().contains("matrix records"));
        reject(
            |m| m.columns.resize(limits::MATRIX_COLUMNS + 1, String::new()),
            "columns are supported",
        );
        reject(
            |m| {
                m.variants
                    .resize(limits::MATRIX_VARIANTS + 1, MatrixVariant::default())
            },
            "variants are supported",
        );
    }
}
