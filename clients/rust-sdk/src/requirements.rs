use crate::model::{
    CellIntent, Definition, Filters, MatrixProduct, MatrixTotals, Origin, ProductIntent,
    SpecMatrix, definition_limits,
};
use std::collections::BTreeSet;

// The server checks the complete definition. Enforce the same ceiling on
// generated edits so a sparse matrix cannot expand unboundedly in a client.
pub(super) const MAX_BYTES: usize = definition_limits::DEFINITION_BYTES;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatrixEdit {
    pub changed: usize,
    /// Inapplicable cells in the requested rectangle.
    pub skipped: usize,
}

/// Select whole product columns without enumerating their configurations,
/// or apply a bounded set of filtered exceptions to exact coordinates.
pub fn set_product_requirements(
    def: &mut Definition,
    key: &str,
    filters: &Filters,
    columns: &[String],
    required: bool,
) -> Result<MatrixEdit, String> {
    let i = def
        .matrices
        .iter()
        .position(|m| m.key == key)
        .ok_or("Unknown Spec Matrix")?;
    let matrix = &def.matrices[i];
    let product = matrix.product.as_ref().ok_or("Select a Cartesian matrix")?;
    let known: BTreeSet<_> = matrix.columns.iter().collect();
    let selected: BTreeSet<_> = columns.iter().collect();
    if selected.is_empty() || !selected.is_subset(&known) {
        return Err("Choose columns in this matrix".into());
    }
    let index = matrix.product_index(def, filters)?;
    let totals = MatrixTotals::product(product, &index, columns)?;
    if totals.rows == 0 {
        return Err("No matching configurations".into());
    }
    let target = if required {
        ProductIntent::Required
    } else {
        ProductIntent::Off
    };
    let opposite = if required {
        totals.off
    } else {
        totals.required
    };
    let count = |n: u64| usize::try_from(n).map_err(|_| "Too many cells");
    let edit = MatrixEdit {
        changed: count(
            totals
                .undecided
                .checked_add(opposite)
                .ok_or("Too many cells")?,
        )?,
        skipped: count(totals.not_applicable)?,
    };
    if edit.changed == 0 {
        return Ok(edit);
    }
    let mut next = product.clone();
    if filters.is_empty() {
        update_columns(product, &mut next, &selected, target);
    } else {
        let limit = "Choose fewer configurations or update an entire column.";
        if totals.rows.saturating_mul(selected.len() as u64)
            > definition_limits::MATRIX_COLUMNS as u64
        {
            return Err(limit.into());
        }
        let mut remaining = MAX_BYTES;
        for n in 0..totals.rows {
            let (config, _) = index.get(n).ok_or("Missing configuration")?;
            for &column in &selected {
                let current = product.cell(&config, column).0;
                if current != ProductIntent::NotApplicable && current != target {
                    next.set_intent(&config, column, target.into());
                }
            }
            if let Some(cells) = next.overrides.get(&config) {
                let cost = serde_json::to_vec(&(&config, cells))
                    .map_err(|e| e.to_string())?
                    .len();
                remaining = remaining.checked_sub(cost).ok_or(limit)?;
            }
        }
        if next.overrides.len() > definition_limits::MATRIX_VARIANTS {
            return Err(limit.into());
        }
    }
    if serde_json::to_vec(&next).map_err(|e| e.to_string())?.len() > MAX_BYTES {
        return Err("Product exceeds 4 MiB. Narrow the selection.".into());
    }
    def.matrices[i].product = Some(next);
    def.matrices[i].origin = Some(Origin::Manual);
    Ok(edit)
}

fn update_columns(
    product: &MatrixProduct,
    next: &mut MatrixProduct,
    selected: &BTreeSet<&String>,
    target: ProductIntent,
) {
    for &key in selected {
        if product.column_intent(key) == ProductIntent::NotApplicable {
            continue;
        }
        let column = next.columns.entry(key.clone()).or_default();
        column.intent = (target != product.default).then_some(target);
        if column.intent.is_none() && column.expected.is_none() {
            next.columns.remove(key);
        }
    }
    for (config, cells) in &product.overrides {
        for key in cells.keys().filter(|k| selected.contains(k)) {
            if product.cell(config, key).0 != ProductIntent::NotApplicable {
                next.set_intent(config, key, target.into());
            }
        }
    }
}

/// Tick or untick a rectangle of explicit, zero-based Configuration and column
/// indices from the displayed revision. Empty selections change nothing.
/// Save the resulting definition against that same revision.
pub fn set_requirements(
    matrix: &mut SpecMatrix,
    rows: &[usize],
    columns: &[usize],
    required: bool,
) -> Result<MatrixEdit, String> {
    let rows = rows.iter().copied().collect::<BTreeSet<_>>();
    let columns = columns.iter().copied().collect::<BTreeSet<_>>();
    if rows.last().is_some_and(|&i| i >= matrix.variants.len())
        || columns.last().is_some_and(|&i| i >= matrix.columns.len())
    {
        return Err("The selection is outside this Spec Matrix".into());
    }
    let target = if required {
        CellIntent::Required
    } else {
        CellIntent::Off
    };
    let mut result = MatrixEdit::default();
    let mut edits = Vec::new();
    let mut remaining = MAX_BYTES;
    for index in rows {
        let mut cells = matrix.variants[index].cells.clone();
        for &column in &columns {
            let key = &matrix.columns[column];
            match cells.get(key) {
                Some(CellIntent::NotApplicable) => result.skipped += 1,
                Some(value) if *value == target => (),
                _ => {
                    cells.insert(key.clone(), target);
                    result.changed += 1;
                }
            }
        }
        if cells != matrix.variants[index].cells {
            let cost = serde_json::to_vec(&cells).map_err(|e| e.to_string())?.len();
            remaining = remaining
                .checked_sub(cost)
                .ok_or("Selection exceeds 4 MiB. Choose fewer rows or columns.")?;
            edits.push((index, cells));
        }
    }
    if result.changed > 0 {
        for (index, cells) in edits {
            matrix.variants[index].cells = cells;
        }
        matrix.origin = Some(Origin::Manual);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MatrixVariant;

    #[test]
    fn whole_columns_stay_sparse_and_filtered_edits_keep_expectations_and_na() {
        let mut def: Definition = serde_json::from_value(serde_json::json!({
            "dimensions":[{"key":"os","values":["a","b","c"]}],
            "matrices":[{"key":"t","dimensions":["os"],"columns":["action:read","action:save"],
                "product":{"default":"off","columns":{"action:save":{"intent":"not_applicable"}},
                "overrides":[
                    {"config":{"os":"a"},"cells":{"action:read":{"intent":"not_applicable"}}},
                    {"config":{"os":"b"},"cells":{"action:read":{"expected":{"text":"OK"}},"action:save":{"intent":"off"}}}
                ]}}]
        })).unwrap();
        let both = def.matrices[0].columns.clone();
        let edited = set_product_requirements(&mut def, "t", &Filters::new(), &both, true).unwrap();
        assert_eq!(
            edited,
            MatrixEdit {
                changed: 3,
                skipped: 3
            }
        );
        let one = Filters::from([("os".into(), vec!["b".into()])]);
        let edited = set_product_requirements(&mut def, "t", &one, &both, false).unwrap();
        assert_eq!(
            edited,
            MatrixEdit {
                changed: 2,
                skipped: 0
            }
        );
        let product = def.matrices[0].product.as_ref().unwrap();
        assert_eq!(product.overrides.len(), 2);
        let config = [("os".into(), "b".into())].into();
        assert_eq!(product.cell(&config, &both[0]).1.unwrap().text, "OK");
        let totals = def.matrices[0].totals(&def).unwrap();
        assert_eq!(
            (totals.off, totals.required, totals.not_applicable),
            (2, 1, 3)
        );
    }

    #[test]
    fn bulk_selection_is_atomic_at_a_million_rows() {
        let mut def: Definition = serde_json::from_value(serde_json::json!({
            "matrices":[{"key":"x","columns":["action:read"],"product":{"default":"off"}}]
        }))
        .unwrap();
        for i in 0..6 {
            let key = format!("d{i}");
            def.matrices[0].dimensions.push(key.clone());
            def.dimensions.push(crate::model::Dimension {
                key,
                values: (0..10).map(|n| n.to_string()).collect(),
                ..Default::default()
            });
        }
        let columns = def.matrices[0].columns.clone();
        let before = def.clone();
        let filter = Filters::from([("d0".into(), vec!["0".into()])]);
        assert!(set_product_requirements(&mut def, "x", &filter, &columns, true).is_err());
        assert_eq!(def, before);
        let edit =
            set_product_requirements(&mut def, "x", &Filters::new(), &columns, true).unwrap();
        assert_eq!(edit.changed, 1_000_000);
        assert!(
            def.matrices[0]
                .product
                .as_ref()
                .unwrap()
                .overrides
                .is_empty()
        );
    }

    #[test]
    fn edits_are_atomic_and_preserve_skipped_and_unselected_cells() {
        let mut matrix = SpecMatrix {
            origin: Some(Origin::Inferred),
            columns: vec!["action:create".into(), "behavior:saved".into()],
            variants: vec![MatrixVariant::default(); 3],
            ..Default::default()
        };
        matrix.variants[1]
            .cells
            .insert("action:create".into(), CellIntent::NotApplicable);
        let initial = matrix.clone();
        assert!(set_requirements(&mut matrix, &[0, 3], &[0], true).is_err());
        assert!(set_requirements(&mut matrix, &[0], &[0, 2], true).is_err());
        assert_eq!(
            set_requirements(&mut matrix, &[1], &[0], true)
                .unwrap()
                .skipped,
            1
        );
        assert_eq!(matrix, initial);
        let edit = set_requirements(&mut matrix, &[0, 1, 0], &[0, 1, 1], true).unwrap();
        assert_eq!(
            edit,
            MatrixEdit {
                changed: 3,
                skipped: 1
            }
        );
        assert_eq!(matrix.origin, Some(Origin::Manual));
        assert_eq!(
            matrix.variants[1].cells["action:create"],
            CellIntent::NotApplicable
        );
        assert!(matrix.variants[2].cells.is_empty());
        assert_eq!(
            set_requirements(&mut matrix, &[0, 1], &[1], true)
                .unwrap()
                .changed,
            0
        );
        assert_eq!(
            set_requirements(&mut matrix, &[0, 2], &[1], false)
                .unwrap()
                .changed,
            2
        );
        assert_eq!(
            matrix.variants[0].cells["action:create"],
            CellIntent::Required
        );
        assert_eq!(matrix.variants[2].cells["behavior:saved"], CellIntent::Off);
    }
}
