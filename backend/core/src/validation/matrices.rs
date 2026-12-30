//! Validate the authored rows without generating a Cartesian product.

use std::collections::{BTreeMap, BTreeSet};

use airstrike_model::{Action, Behavior, Definition, MatrixProfiles, SpecMatrix};

mod product;

use super::{filters::Domains, index, limits, valid_key};

pub(super) fn check(
    def: &Definition,
    domains: &Domains<'_>,
    actions: &BTreeMap<&str, &Action>,
    behaviors: &BTreeMap<&str, &Behavior>,
) -> Result<(), String> {
    index("matrix", &def.matrices, limits::MATRICES, |m| &m.key)?;
    for matrix in &def.matrices {
        columns(matrix, actions, behaviors)
            .and_then(|columns| {
                variants(matrix, domains, &columns)?;
                if let Some(product) = &matrix.product {
                    product::check(def, matrix, product, &columns, behaviors)?;
                }
                Ok(())
            })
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
                    return Err(format!("Unknown operation '{key}'"));
                }
                grouped.insert(key);
            }
            Some(("behavior", key)) if valid_key(key) => {
                let behavior = behaviors
                    .get(key)
                    .ok_or_else(|| format!("Unknown expected behavior '{key}'"))?;
                individual.insert(behavior.action.as_str());
            }
            _ => {
                return Err(format!(
                    "Column {} needs an operation (action:<key>) or expected behavior (behavior:<key>)",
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
            "Operation '{key}' overlaps one of its expected behavior columns"
        ));
    }
    Ok(columns)
}

fn variants(
    matrix: &SpecMatrix,
    domains: &Domains<'_>,
    columns: &BTreeSet<&str>,
) -> Result<(), String> {
    if matrix.variants.len() > limits::MATRIX_VARIANTS {
        return Err(format!(
            "At most {} configurations are supported",
            limits::MATRIX_VARIANTS
        ));
    }
    domains.check(&matrix.values)?;
    let mut axes = domains.axes(&matrix.dimensions)?;
    // Profiles express compatibility across all shared values. A local
    // selection can temporarily hide some or even all of these combinations.
    if matrix.profiles.len() > limits::MATRIX_PROFILES {
        return Err(format!(
            "At most {} profiles are supported",
            limits::MATRIX_PROFILES
        ));
    }
    for (i, profile) in matrix.profiles.iter().enumerate() {
        domains
            .check(&profile.when)
            .map_err(|e| format!("{e} in profile {}", i + 1))?;
        for key in profile.when.keys() {
            if !axes.contains_key(key.as_str()) {
                return Err(format!("Unused parameter '{key}' in profile {}", i + 1));
            }
        }
    }
    let profiles = MatrixProfiles::new(&matrix.profiles)?;
    let subsets: Vec<(_, BTreeSet<_>)> = matrix
        .values
        .iter()
        .map(|(dim, values)| (dim.as_str(), values.iter().map(String::as_str).collect()))
        .collect();
    for (dim, values) in &subsets {
        *axes
            .get_mut(dim)
            .ok_or_else(|| format!("Subset for unused parameter '{dim}'"))? = values;
    }

    let mut seen = BTreeSet::new();
    for (i, row) in matrix.variants.iter().enumerate() {
        let n = i + 1;
        for (&dim, values) in &axes {
            let value = row
                .config
                .get(dim)
                .ok_or_else(|| format!("Missing parameter '{dim}' in configuration {n}"))?;
            if !values.contains(value.as_str()) {
                return Err(format!(
                    "Invalid value for parameter '{dim}' in configuration {n}"
                ));
            }
        }
        if row.config.len() != axes.len() {
            return Err(format!("Unexpected parameter in configuration {n}"));
        }
        if !profiles.matches(&row.config) {
            return Err(format!(
                "Configuration {n} does not match any supported profile"
            ));
        }
        if !seen.insert(&row.config) {
            return Err(format!("Duplicate configuration in row {n}"));
        }
        // Missing entries are undecided. A tick without an applicable
        // expectation remains visible as a gap during planning.
        if row
            .cells
            .keys()
            .any(|column| !columns.contains(column.as_str()))
        {
            return Err(format!(
                "Cell references an undeclared column in configuration {n}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::validate;
    use airstrike_model::{CellIntent, Definition, MatrixProfile, MatrixVariant};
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
            ("open", "needs an operation (action:<key>)"),
            ("case:save", "needs an operation (action:<key>)"),
            ("action:save:extra", "needs an operation (action:<key>)"),
            ("action:missing", "Unknown operation"),
            ("behavior:absent", "Unknown expected behavior"),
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
            "undeclared column in configuration 2",
        );
    }

    #[test]
    fn restrict_rows_to_unique_combinations_of_the_exact_local_domains() {
        reject(|m| m.dimensions.push("os".into()), "Duplicate parameter");
        reject(|m| m.dimensions.push("unknown".into()), "Unknown parameter");
        reject(
            |m| {
                m.values.insert("format".into(), vec!["pdf".into()]);
            },
            "unused parameter",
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
            "Missing parameter 'role'",
        );
        for (dim, value, reason) in [
            ("format", "html", "Unexpected parameter"),
            ("role", "editor", "Invalid value for parameter 'role'"),
            ("os", "unknown", "Invalid value for parameter 'os'"),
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
    fn profiles_are_local_and_may_cover_values_outside_the_current_selection() {
        let mut def = editing();
        let mut independent = def.matrices[0].clone();
        independent.key = "other".into();
        def.matrices.push(independent);
        def.matrices[0].profiles = serde_json::from_value(json!([
            {"when":{"os":["linux"],"role":["editor","viewer"]}},
            {"when":{"os":["mac"],"role":["editor"]}}
        ]))
        .unwrap();
        // The mac viewer remains valid on the unrestricted second sheet.
        def.matrices[0].variants.pop();
        validate(&def).unwrap();
        def.matrices[0].variants.clear();
        def.matrices[0]
            .values
            .insert("os".into(), vec!["mac".into()]);
        validate(&def).unwrap();
        def.matrices[0].values.clear();
        def.matrices[0].variants.push(MatrixVariant {
            config: [
                ("os".into(), "mac".into()),
                ("role".into(), "editor".into()),
            ]
            .into(),
            ..Default::default()
        });
        validate(&def).unwrap();
    }

    #[test]
    fn require_valid_profile_filters_and_reject_even_unticked_unsupported_rows() {
        for (when, reason) in [
            (json!({}), "needs at least one parameter"),
            (json!({"format":["pdf"]}), "Unused parameter 'format'"),
            (json!({"missing":["pdf"]}), "Unknown filter parameter"),
            (json!({"role":[]}), "Empty filter"),
            (json!({"role":["typo"]}), "Unknown filter value"),
            (json!({"os":["mac","mac"]}), "Duplicate filter value"),
            (
                json!({"os":["linux"]}),
                "Configuration 2 does not match any supported profile",
            ),
        ] {
            reject(
                |matrix| {
                    matrix.variants[1].cells.clear();
                    matrix.profiles.push(MatrixProfile {
                        when: serde_json::from_value(when).unwrap(),
                        ..Default::default()
                    });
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
            |m| {
                m.profiles
                    .resize(limits::MATRIX_PROFILES + 1, MatrixProfile::default())
            },
            "profiles are supported",
        );
        reject(
            |m| m.columns.resize(limits::MATRIX_COLUMNS + 1, String::new()),
            "columns are supported",
        );
        reject(
            |m| {
                m.variants
                    .resize(limits::MATRIX_VARIANTS + 1, MatrixVariant::default())
            },
            "configurations are supported",
        );
    }
}
