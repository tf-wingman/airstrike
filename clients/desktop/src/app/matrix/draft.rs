//! A checkbox draft belongs to one Target revision and one named table.
//! Never apply row indices from an older definition to a refreshed one.
use super::*;
use airstrike_sdk::{MatrixEdit, set_requirements};

pub(super) struct Draft {
    pub revision: i32,
    pub table: SpecMatrix,
    target: Uuid,
}

impl Draft {
    pub fn begin(target: &Target, table: &SpecMatrix) -> Self {
        Self {
            revision: target.revision,
            target: target.id,
            table: table.clone(),
        }
    }

    pub fn edit(
        &mut self,
        rows: &[usize],
        columns: &[usize],
        required: bool,
    ) -> Result<MatrixEdit, String> {
        set_requirements(&mut self.table, rows, columns, required)
    }

    pub fn base<'a>(&self, current: &'a TargetDetail) -> Option<&'a SpecMatrix> {
        if current.target.id != self.target || current.target.revision != self.revision {
            return None;
        }
        current
            .definition
            .matrices
            .iter()
            .find(|t| t.key == self.table.key)
    }

    pub fn changed(&self, current: &TargetDetail) -> Option<usize> {
        let base = self.base(current)?;
        // A draft never adds or drops rows or columns. A missing decision
        // may become "off" or "required", but editing cannot remove a key.
        Some(
            self.table
                .variants
                .iter()
                .zip(&base.variants)
                .map(|(row, old)| {
                    row.cells
                        .iter()
                        .filter(|(k, v)| old.cells.get(*k) != Some(*v))
                        .count()
                })
                .sum(),
        )
    }

    pub fn save(&self, current: &TargetDetail) -> Option<SaveDefinition> {
        let n = self.changed(current)?;
        if n == 0 {
            return None;
        }
        let mut definition = current.definition.clone();
        let matrix = definition
            .matrices
            .iter_mut()
            .find(|m| m.key == self.table.key)?;
        *matrix = self.table.clone();
        Some(SaveDefinition {
            revision: self.revision,
            definition,
            reason: format!(
                "Update {} in matrix {}",
                quantity(n, "requirement"),
                self.table.key
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> TargetDetail {
        serde_json::from_value(serde_json::json!({
            "target":{"revision":7,"access":"operator"},
            "definition":{"matrices":[
                {"key":"other","name":"Other"},
                {"key":"edit","name":"Edit","origin":"approved","dimensions":["role"],
                 "columns":["action:read","action:publish"],
                 "variants":[
                   {"config":{"role":"viewer"},"cells":{"action:read":"required","action:publish":"not_applicable"}},
                   {"config":{"role":"editor"},"cells":{"action:read":"off"}}
                 ]}
            ]}
        })).unwrap()
    }

    #[test]
    fn saved_changes_are_exact_and_preserve_all_sibling_definitions() {
        let detail = target();
        let mut draft = Draft::begin(&detail.target, &detail.definition.matrices[1]);
        assert!(draft.save(&detail).is_none());
        let edit = draft.edit(&[1], &[0], true).unwrap();
        assert_eq!(edit.changed, 1);
        assert_eq!(draft.changed(&detail), Some(1));
        draft.edit(&[1], &[0], false).unwrap();
        assert!(draft.save(&detail).is_none());
        let edit = draft.edit(&[0, 1], &[0, 1], true).unwrap();
        assert_eq!((edit.changed, edit.skipped), (2, 1));
        let saved = draft.save(&detail).unwrap();
        assert_eq!(saved.revision, 7);
        assert_eq!(saved.definition.matrices[0], detail.definition.matrices[0]);
        let table = &saved.definition.matrices[1];
        assert_eq!(table.origin, Some(Origin::Manual));
        assert_eq!(
            table.variants[0].cells["action:publish"],
            CellIntent::NotApplicable
        );
        assert_eq!(
            table.variants[1].cells["action:publish"],
            CellIntent::Required
        );
        assert_eq!(
            detail.definition.matrices[1].variants[1].cells["action:read"],
            CellIntent::Off
        );
    }

    #[test]
    fn refreshing_or_changing_target_cannot_reassign_pending_edits() {
        let mut detail = target();
        let mut draft = Draft::begin(&detail.target, &detail.definition.matrices[1]);
        draft.edit(&[0], &[0], false).unwrap();
        detail.target.revision += 1;
        assert!(draft.save(&detail).is_none());
        detail.target.revision -= 1;
        detail.target.id = Uuid::new_v4();
        assert!(draft.save(&detail).is_none());
    }
}
