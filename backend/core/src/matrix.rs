//! Coordinate edits are revision-bound by the caller. Stage an entire batch
//! against one immutable definition and validate before returning a replacement.
use airstrike_model::{Definition, MatrixCellEdit, ProductIntent, definition_limits};
use std::collections::{BTreeMap, BTreeSet};

pub fn edit_cells(base: &Definition, edits: &[MatrixCellEdit]) -> Result<Definition, String> {
    if edits.is_empty() || edits.len() > definition_limits::MATRIX_COLUMNS {
        return Err("Send between 1 and 16,384 cell edits".into());
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut seen = BTreeSet::new();
    for edit in edits {
        if !seen.insert((&edit.matrix, &edit.config, &edit.column)) {
            return Err("A cell can be edited only once per request".into());
        }
        if (edit.expected.is_some() && edit.reset_expected)
            || (edit.intent.is_none() && edit.expected.is_none() && !edit.reset_expected)
        {
            return Err("Specify an intent, an expectation or an expectation reset".into());
        }
        groups.entry(&edit.matrix).or_default().push(edit);
    }

    let mut next = base.clone();
    for (original, matrix) in base.matrices.iter().zip(&mut next.matrices) {
        let Some(group) = groups.remove(&original.key) else {
            continue;
        };
        let columns = original.columns.iter().collect::<BTreeSet<_>>();
        let rows = original
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| (&v.config, i))
            .collect::<BTreeMap<_, _>>();
        let index = original
            .product
            .as_ref()
            .map(|_| original.product_index(base, &Default::default()))
            .transpose()?;
        for edit in group {
            if !columns.contains(&edit.column) {
                return Err("The selected column does not exist in this matrix".into());
            }
            let (config, key) = (&edit.config, &edit.column);
            let invalid = "A cell edit must identify one complete, supported configuration";
            let stale = "The cell decision has changed. Refresh the matrix";
            if let (Some(product), Some(index)) = (&mut matrix.product, &index) {
                if !index.contains(config) {
                    return Err(invalid.into());
                }
                if product.cell(config, key).0 != ProductIntent::from(edit.from) {
                    return Err(stale.into());
                }
                let mut local = product
                    .overrides
                    .get(config)
                    .and_then(|cells| cells.get(key))
                    .cloned()
                    .unwrap_or_default();
                if edit.expected.is_some() || edit.reset_expected {
                    local.expected.clone_from(&edit.expected);
                }
                if let Some(intent) = edit.intent {
                    local.intent = Some(intent);
                }
                product.set_cell(config, key, local);
            } else {
                if edit.expected.is_some() || edit.reset_expected {
                    return Err(
                        "Use a Cartesian matrix to override an expectation on one cell".into(),
                    );
                }
                let row = &mut matrix.variants[*rows.get(config).ok_or(invalid)?];
                if row.cells.get(key).copied() != edit.from {
                    return Err(stale.into());
                }
                match edit.intent.and_then(Option::from) {
                    Some(intent) => {
                        row.cells.insert(key.clone(), intent);
                    }
                    None => {
                        row.cells.remove(key);
                    }
                }
            }
        }
    }
    if !groups.is_empty() {
        return Err("The selected Spec Matrix does not exist".into());
    }
    crate::validation::validate(&next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{CellIntent, SpecMatrix};
    use serde_json::json;

    fn sample() -> (Definition, MatrixCellEdit) {
        let def = serde_json::from_value(json!({
            "dimensions":[{"key":"os","values":["linux","mac"]}],
            "actions":[{"key":"open"}],
            "matrices":[{"key":"all","dimensions":["os"],"columns":["action:open"],
                "product":{"default":"required","columns":{"action:open":{"expected":{"text":"Read only"}}}}},
                {"key":"some","dimensions":["os"],"columns":["action:open"],"variants":[{"config":{"os":"mac"}}]}]
        })).unwrap();
        let edit = serde_json::from_value(
            json!({"matrix":"all","column":"action:open","config":{"os":"linux"},
            "from":"required","intent":"off","expected":{"text":"Read and write"}}),
        )
        .unwrap();
        (def, edit)
    }

    #[test]
    fn edits_update_independent_properties_and_drop_only_the_final_override() {
        let (def, mut edit) = sample();
        let saved = edit_cells(&def, &[edit.clone()]).unwrap();
        assert!(saved.matrices[0].variants.is_empty());
        assert!(
            edit_cells(&saved, &[edit.clone()])
                .unwrap_err()
                .contains("decision")
        );
        edit.from = Some(CellIntent::Off);
        edit.intent = Some(ProductIntent::Required);
        edit.expected = None;
        let updated = edit_cells(&saved, &[edit.clone()]).unwrap();
        let product = updated.matrices[0].product.as_ref().unwrap();
        assert_eq!(
            product.cell(&edit.config, &edit.column).1.unwrap().text,
            "Read and write"
        );
        edit.from = Some(CellIntent::Required);
        edit.reset_expected = true;
        edit.intent = None;
        assert_eq!(edit_cells(&updated, &[edit]).unwrap(), def);
    }

    #[test]
    fn a_bad_edit_rejects_the_whole_batch_even_when_a_noop_would_be_pruned() {
        let (def, edit) = sample();
        let second: MatrixCellEdit =
            serde_json::from_value(json!({"matrix":"some","column":"action:open",
            "config":{"os":"mac"},"from":null,"intent":"required"}))
            .unwrap();
        let next = edit_cells(&def, &[edit.clone(), second.clone()]).unwrap();
        let SpecMatrix { variants, .. } = &next.matrices[1];
        assert_eq!(variants[0].cells[&edit.column], CellIntent::Required);
        let mut invalid = edit.clone();
        invalid.config.insert("os".into(), "other".into());
        invalid.expected = None;
        invalid.intent = Some(ProductIntent::Required);
        assert!(edit_cells(&def, &[second, invalid]).is_err());
        assert!(edit_cells(&def, &[edit.clone(), edit]).is_err());
        assert_eq!(def, sample().0);
    }

    #[test]
    fn ambiguous_wire_edits_are_rejected() {
        let (_, edit) = sample();
        let mut raw = json!(edit);
        raw["intent"] = json!(null);
        assert!(serde_json::from_value::<MatrixCellEdit>(raw).is_err());
        let mut raw = json!(edit);
        raw.as_object_mut().unwrap().remove("from");
        assert!(serde_json::from_value::<MatrixCellEdit>(raw).is_err());
    }
}
