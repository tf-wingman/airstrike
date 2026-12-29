//! Apply precise Coordinator edits without replacing the rows outside the
//! supplied context. Storage compares the revision and owner access on save.

use super::Object;
use airstrike_model::{CellIntent, Labels, Origin, SpecMatrix};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    matrix: String,
    config: Labels,
    column: String,
    from: Option<CellIntent>,
    intent: CellIntent,
}

pub(super) fn apply(matrices: &mut [SpecMatrix], edits: Vec<Object<Edit>>) -> Result<(), String> {
    if edits.is_empty() {
        return Ok(());
    }
    let mut pending = BTreeMap::new();
    for Object(edit) in edits {
        if edit.intent == CellIntent::NotApplicable {
            return Err("Manage applicability through a matrix rule.".into());
        }
        let prior = pending
            .entry(edit.matrix)
            .or_insert_with(BTreeMap::new)
            .entry(edit.config)
            .or_insert_with(BTreeMap::new)
            .insert(edit.column, (edit.from, edit.intent));
        if prior.is_some() {
            return Err("A cell can be edited only once per request.".into());
        }
    }
    for matrix in matrices {
        let Some(mut rows) = pending.remove(&matrix.key) else {
            continue;
        };
        if matrix.origin == Some(Origin::Approved) {
            return Err("Edit approved matrices directly in the Target.".into());
        }
        let columns: BTreeSet<_> = matrix.columns.iter().collect();
        for row in &mut matrix.variants {
            let Some(cells) = rows.remove(&row.config) else {
                continue;
            };
            for (column, (from, intent)) in cells {
                if !columns.contains(&column) {
                    return Err("The selected column does not exist in this matrix.".into());
                }
                let current = row.cells.get(&column).copied();
                if current == Some(CellIntent::NotApplicable) || current != from {
                    return Err("Review the cell's current state and applicability.".into());
                }
                row.cells.insert(column, intent);
            }
        }
        if !rows.is_empty() {
            return Err("A cell edit must identify one complete, existing variant.".into());
        }
    }
    if !pending.is_empty() {
        return Err("The selected Spec Matrix does not exist.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Mode::*, author::parse};
    use airstrike_model::{AgentRole::*, Definition};
    use serde_json::json;

    fn sample() -> Definition {
        serde_json::from_value(json!({
            "dimensions":[{"key":"role","values":["reader","editor"]}],
            "actions":[{"key":"read"},{"key":"save"}],
            "matrices":[{
                "key":"docs","origin":"manual","dimensions":["role"],
                "columns":["action:read","action:save"],
                "variants":[
                    {"config":{"role":"reader"},"cells":{"action:read":"required","action:save":"not_applicable"}},
                    {"config":{"role":"editor"},"cells":{"action:save":"off"}}
                ]
            }]
        })).unwrap()
    }

    #[test]
    fn a_coordinator_edit_changes_only_the_requested_cells() {
        let original = sample();
        let reply = json!({"answer":"Edit the requirements.","cell_edits":[
            {"matrix":"docs","column":"action:read","config":{"role":"reader"},"from":"required","intent":"off"},
            {"matrix":"docs","column":"action:read","config":{"role":"editor"},"from":null,"intent":"required"},
            {"matrix":"docs","column":"action:save","config":{"role":"editor"},"from":"off","intent":"required"}
        ]}).to_string();
        for (role, mode) in [
            (Coordinator, Run),
            (Coordinator, Iterate),
            (Coordinator, Discover),
            (Discovery, Edit),
            (Specification, Edit),
            (CaseAuthor, Edit),
        ] {
            assert!(parse(role, mode, &reply, &original).is_err());
        }
        let next = parse(Coordinator, Edit, &reply, &original)
            .unwrap()
            .changes
            .unwrap();
        let mut expected = original.clone();
        let rows = &mut expected.matrices[0].variants;
        rows[0].cells.insert("action:read".into(), CellIntent::Off);
        rows[1]
            .cells
            .insert("action:read".into(), CellIntent::Required);
        rows[1]
            .cells
            .insert("action:save".into(), CellIntent::Required);
        assert_eq!(next, expected);
        airstrike_core::validation::validate(&next).unwrap();
        assert!(parse(Coordinator, Edit, &reply, &next).is_err());
        let mut protected = original;
        protected.matrices[0].origin = Some(Origin::Approved);
        assert!(parse(Coordinator, Edit, &reply, &protected).is_err());
    }

    #[test]
    fn a_malformed_or_stale_patch_rejects_the_entire_edit() {
        let original = sample();
        let edit = json!({"matrix":"docs","column":"action:read","config":{"role":"reader"},"from":"required","intent":"off"});
        for bad in [
            edit.clone(),
            json!({"matrix":"unknown","column":"action:save","config":{"role":"editor"},"from":"off","intent":"required"}),
            json!({"matrix":"docs","column":"action:delete","config":{"role":"editor"},"intent":"required"}),
            json!({"matrix":"docs","column":"action:save","config":{},"from":"off","intent":"required"}),
            json!({"matrix":"docs","column":"action:save","config":{"role":"editor"},"intent":"required"}),
            json!({"matrix":"docs","column":"action:save","config":{"role":"editor"},"from":"off","intent":"not_applicable"}),
            json!({"matrix":"docs","column":"action:save","config":{"role":"reader"},"from":"not_applicable","intent":"required"}),
            json!(["docs",{"role":"editor"},"action:save","off","required"]),
        ] {
            let reply = json!({"answer":"Edit","cell_edits":[edit,bad]}).to_string();
            assert!(parse(Coordinator, Edit, &reply, &original).is_err());
        }
        let mixed =
            json!({"answer":"Edit","cell_edits":[edit],"changes":{"matrices":[{"key":"new"}]}});
        assert!(parse(Coordinator, Edit, &mixed.to_string(), &original).is_err());
        let duplicate = r#"{"answer":"Edit","cell_edits":[{"matrix":"docs","column":"action:read","config":{"role":"editor","role":"reader"},"from":"required","intent":"off"}]}"#;
        assert!(parse(Coordinator, Edit, duplicate, &original).is_err());
        assert_eq!(original, sample());
    }
}
