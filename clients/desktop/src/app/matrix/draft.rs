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

    fn changes<'a>(
        &'a self,
        base: &'a SpecMatrix,
    ) -> impl Iterator<Item = (&'a Labels, &'a String, CellIntent)> {
        self.table
            .variants
            .iter()
            .enumerate()
            .flat_map(move |(i, row)| {
                row.cells.iter().filter_map(move |(key, &value)| {
                    let old = match &base.product {
                        Some(p) => p.cell(&row.config, key).0.into(),
                        None => base.variants[i].cells.get(key).copied(),
                    };
                    (old != Some(value)).then_some((&row.config, key, value))
                })
            })
    }

    pub fn changed(&self, current: &TargetDetail) -> Option<usize> {
        Some(self.changes(self.base(current)?).count())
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
        if let Some(product) = &mut matrix.product {
            for (config, key, intent) in self.changes(self.base(current)?) {
                product.set_intent(config, key, Some(intent));
            }
            matrix.origin = Some(Origin::Manual);
        } else {
            *matrix = self.table.clone();
        }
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
    fn product_drafts_write_only_changed_coordinates_and_keep_local_expectations() {
        let mut detail = target();
        let matrix = &mut detail.definition.matrices[1];
        let mut window = matrix.clone();
        window.variants.remove(0);
        matrix.variants.clear();
        matrix.product = Some(serde_json::from_value(serde_json::json!({
            "default":"undecided",
            "overrides":[
                {"config":{"role":"editor"},"cells":{"action:read":{"intent":"off","expected":{"text":"Public"}}}},
                {"config":{"role":"viewer"},"cells":{"action:publish":{"intent":"not_applicable"}}}
            ]
        })).unwrap());
        let mut draft = Draft::begin(&detail.target, &window);
        assert!(draft.save(&detail).is_none());
        draft.edit(&[0], &[0], true).unwrap();
        assert_eq!(draft.changed(&detail), Some(1));
        let saved = draft.save(&detail).unwrap();
        let matrix = &saved.definition.matrices[1];
        assert!(matrix.variants.is_empty());
        let product = matrix.product.as_ref().unwrap();
        assert_eq!(product.overrides.len(), 2);
        let (intent, expected) = product.cell(&window.variants[0].config, "action:read");
        assert_eq!(intent, ProductIntent::Required);
        assert_eq!(expected.unwrap().text, "Public");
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
