use crate::model::{CellIntent, Origin, SpecMatrix};
use std::collections::BTreeSet;

// The server checks the complete definition. Enforce the same ceiling on
// generated edits so a sparse matrix cannot expand unboundedly in a client.
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatrixEdit {
    pub changed: usize,
    /// Inapplicable cells in the requested rectangle.
    pub skipped: usize,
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
