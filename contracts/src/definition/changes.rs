//! Semantic changes between two saved definitions. Visit declarations and
//! stored exceptions only. A default change is one event at its own scope.
use super::*;
use std::collections::BTreeSet;

#[derive(Debug, Serialize, PartialEq)]
pub struct CellState<'a> {
    pub intent: ProductIntent,
    pub expected: Option<&'a CellExpectation>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MatrixChange<'a> {
    /// Shared rules may affect any number of cells in several matrices.
    Shared {
        collection: &'static str,
        key: &'a str,
        change: ChangeKind,
    },
    /// A changed shape needs a fresh read of the supported coordinates.
    Layout { matrix: &'a str, change: ChangeKind },
    Row {
        matrix: &'a str,
        config: &'a Labels,
        change: ChangeKind,
    },
    Default {
        matrix: &'a str,
        before: ProductIntent,
        after: ProductIntent,
    },
    Column {
        matrix: &'a str,
        column: &'a str,
        before: CellState<'a>,
        after: CellState<'a>,
    },
    Cell {
        matrix: &'a str,
        config: &'a Labels,
        column: &'a str,
        before: CellState<'a>,
        after: CellState<'a>,
    },
}

fn pair<'a, K: Ord, V>(a: &'a BTreeMap<K, V>, b: &'a BTreeMap<K, V>) -> BTreeSet<&'a K> {
    a.keys().chain(b.keys()).collect()
}

fn column<'a>(product: &'a MatrixProduct, key: &str) -> CellState<'a> {
    CellState {
        intent: product.column_intent(key),
        expected: product.columns.get(key).and_then(|c| c.expected.as_ref()),
    }
}

fn product_changes<'a>(
    matrix: &'a str,
    a: &'a MatrixProduct,
    b: &'a MatrixProduct,
    changes: &mut Vec<MatrixChange<'a>>,
) {
    if a.default != b.default {
        changes.push(MatrixChange::Default {
            matrix,
            before: a.default,
            after: b.default,
        });
    }
    for key in pair(&a.columns, &b.columns) {
        if a.columns.get(key) == b.columns.get(key) {
            continue;
        }
        let (before, after) = (column(a, key), column(b, key));
        if before != after {
            changes.push(MatrixChange::Column {
                matrix,
                column: key,
                before,
                after,
            });
        }
    }
    for config in pair(&a.overrides, &b.overrides) {
        let left = a.overrides.get(config);
        let right = b.overrides.get(config);
        if left == right {
            continue;
        }
        let keys: BTreeSet<_> = left
            .into_iter()
            .chain(right)
            .flat_map(|cells| cells.keys())
            .collect();
        for key in keys {
            if left.and_then(|m| m.get(key)) == right.and_then(|m| m.get(key)) {
                continue;
            }
            let resolve = |product: &'a MatrixProduct| {
                let (intent, expected) = product.cell(config, key);
                CellState { intent, expected }
            };
            let (before, after) = (resolve(a), resolve(b));
            if before != after {
                changes.push(MatrixChange::Cell {
                    matrix,
                    config,
                    column: key,
                    before,
                    after,
                });
            }
        }
    }
}

fn picked_changes<'a>(a: &'a SpecMatrix, b: &'a SpecMatrix, changes: &mut Vec<MatrixChange<'a>>) {
    let matrix = b.key.as_str();
    let rows = |m: &'a SpecMatrix| {
        m.variants
            .iter()
            .map(|v| (&v.config, &v.cells))
            .collect::<BTreeMap<_, _>>()
    };
    let (left, right) = (rows(a), rows(b));
    for &config in pair(&left, &right) {
        let (Some(x), Some(y)) = (left.get(config), right.get(config)) else {
            let change = if left.contains_key(config) {
                ChangeKind::Removed
            } else {
                ChangeKind::Added
            };
            changes.push(MatrixChange::Row {
                matrix,
                config,
                change,
            });
            continue;
        };
        if x == y {
            continue;
        }
        for key in pair(x, y) {
            let state = |intent: Option<&CellIntent>| CellState {
                intent: intent.copied().into(),
                expected: None,
            };
            let (before, after) = (state(x.get(key)), state(y.get(key)));
            if before != after {
                changes.push(MatrixChange::Cell {
                    matrix,
                    config,
                    column: key,
                    before,
                    after,
                });
            }
        }
    }
}

/// Compare pinned revisions of the same Target. The caller verifies that
/// identity. Changes are sorted by collection, stable key and coordinate.
pub fn matrix_changes<'a>(before: &'a Definition, after: &'a Definition) -> Vec<MatrixChange<'a>> {
    let mut changes = Vec::new();
    macro_rules! shared {
        ($field:ident) => {{
            let a: BTreeMap<_, _> = before.$field.iter().map(|x| (x.key.as_str(), x)).collect();
            let b: BTreeMap<_, _> = after.$field.iter().map(|x| (x.key.as_str(), x)).collect();
            for &key in pair(&a, &b) {
                let change = match (a.get(key), b.get(key)) {
                    (None, _) => ChangeKind::Added,
                    (_, None) => ChangeKind::Removed,
                    (x, y) if x != y => ChangeKind::Modified,
                    _ => continue,
                };
                changes.push(MatrixChange::Shared {
                    collection: stringify!($field),
                    key,
                    change,
                });
            }
        }};
    }
    shared!(dimensions);
    shared!(actions);
    shared!(behaviors);
    shared!(exclusions);
    let matrices = |def: &'a Definition| {
        def.matrices
            .iter()
            .map(|m| (m.key.as_str(), m))
            .collect::<BTreeMap<_, _>>()
    };
    let (a, b) = (matrices(before), matrices(after));
    for &matrix in pair(&a, &b) {
        let (Some(x), Some(y)) = (a.get(matrix), b.get(matrix)) else {
            let change = if a.contains_key(matrix) {
                ChangeKind::Removed
            } else {
                ChangeKind::Added
            };
            changes.push(MatrixChange::Layout { matrix, change });
            continue;
        };
        if x == y {
            continue;
        }
        if x.dimensions != y.dimensions
            || x.columns != y.columns
            || x.values != y.values
            || x.profiles != y.profiles
            || x.product.is_some() != y.product.is_some()
            || x.description != y.description
            || x.name != y.name
        {
            changes.push(MatrixChange::Layout {
                matrix,
                change: ChangeKind::Modified,
            });
        }
        match (&x.product, &y.product) {
            (Some(first), Some(second)) => product_changes(matrix, first, second, &mut changes),
            (None, None) => picked_changes(x, y, &mut changes),
            _ => {}
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn changes_preserve_scope_and_resolve_the_prior_effective_properties() {
        let a:Definition=serde_json::from_value(json!({
            "dimensions":[{"key":"os","values":["a","b"]}],
            "matrices":[
                {"key":"all","dimensions":["os"],"columns":["action:open","action:save"],
                 "product":{"default":"required","columns":{"action:open":{"intent":"off","expected":{"text":"Read"}}}}},
                {"key":"few","dimensions":["os"],"columns":["action:save"],"variants":[{"config":{"os":"b"}}]}
            ]
        })).unwrap();
        let mut b = a.clone();
        b.dimensions[0].values.push("c".into());
        let p = b.matrices[0].product.as_mut().unwrap();
        p.default = ProductIntent::Off;
        p.columns.get_mut("action:open").unwrap().intent = Some(ProductIntent::Required);
        let config = Labels::from([("os".into(), "b".into())]);
        p.set_cell(
            &config,
            "action:open",
            ProductCell {
                intent: None,
                expected: Some(CellExpectation {
                    text: "Write".into(),
                    ..Default::default()
                }),
            },
        );
        b.matrices[1].variants[0]
            .cells
            .insert("action:save".into(), CellIntent::Required);
        let changes = json!(matrix_changes(&a, &b));
        assert_eq!(changes.as_array().unwrap().len(), 5);
        assert_eq!(changes[0]["collection"], "dimensions");
        assert_eq!(changes[1]["kind"], "default");
        assert_eq!(changes[2]["kind"], "column");
        assert_eq!(
            changes[3],
            json!({"kind":"cell","matrix":"all","config":{"os":"b"},"column":"action:open",
            "before":{"intent":"off","expected":{"text":"Read"}},
            "after":{"intent":"required","expected":{"text":"Write"}}})
        );
        assert_eq!(changes[4]["before"]["intent"], "undecided");
        let reset = json!(matrix_changes(&b, &a));
        assert_eq!(reset[3]["after"], changes[3]["before"]);
        assert!(matrix_changes(&a, &a).is_empty());
    }

    #[test]
    fn a_default_change_on_an_unrepresentable_product_stays_one_event() {
        let mut a = Definition::default();
        for i in 0..64 {
            a.dimensions.push(Dimension {
                key: format!("d{i}"),
                values: vec!["0".into(), "1".into()],
                ..Default::default()
            });
        }
        a.matrices.push(SpecMatrix {
            key: "all".into(),
            dimensions: a.dimensions.iter().map(|d| d.key.clone()).collect(),
            columns: vec!["action:send".into()],
            product: Some(MatrixProduct::default()),
            ..Default::default()
        });
        let mut b = a.clone();
        b.matrices[0].product.as_mut().unwrap().default = ProductIntent::Required;
        assert_eq!(matrix_changes(&a, &b).len(), 1);
    }
}
