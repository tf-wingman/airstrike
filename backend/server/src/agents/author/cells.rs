//! Apply precise Coordinator edits without replacing the rows outside the
//! supplied context. Storage compares the revision and owner access on save.

use airstrike_model::{CellIntent, Definition, MatrixCellEdit, Origin, ProductIntent, SpecMatrix};
use std::collections::{BTreeMap, BTreeSet};

/// A proposal may be based on a sampled matrix. A complete replacement can
/// extend the table, but only an explicit cell edit can change an old decision.
pub(super) fn preserve(current: &[SpecMatrix], changes: &[SpecMatrix]) -> Result<(), String> {
    if changes.is_empty() {
        return Ok(());
    }
    let revisions: BTreeMap<_, _> = changes.iter().map(|m| (&m.key, m)).collect();
    for prior in current {
        let Some(next) = revisions.get(&prior.key) else {
            continue;
        };
        if prior.product != next.product
            || (prior.product.is_some()
                && (prior.dimensions != next.dimensions
                    || prior.columns != next.columns
                    || prior.values != next.values
                    || prior.profiles != next.profiles))
        {
            return Err("Preserve the existing Cartesian domain, defaults and overrides. Use explicit cell edits for individual changes.".into());
        }
        // A sampled table can include every saved row but omit the rules
        // governing future rows. Losing a profile list would allow everything.
        if !prior.profiles.is_empty() && next.profiles != prior.profiles {
            return Err("Keep the matrix's supported profiles unchanged.".into());
        }
        if prior
            .values
            .keys()
            .any(|key| !next.values.contains_key(key))
        {
            return Err("Keep explicit matrix value selections when revising a table.".into());
        }
        let columns: BTreeSet<_> = prior.columns.iter().collect();
        if !columns.is_subset(&next.columns.iter().collect())
            || prior
                .dimensions
                .iter()
                .any(|d| !next.dimensions.contains(d))
        {
            return Err(
                "Keep every parameter and column. Remove them directly in Spec Matrices.".into(),
            );
        }
        let variants: BTreeMap<_, _> = next
            .variants
            .iter()
            .map(|v| (&v.config, &v.cells))
            .collect();
        for row in &prior.variants {
            let Some(cells) = variants.get(&row.config) else {
                return Err(
                    "Keep every matrix configuration. Remove rows directly in Spec Matrices."
                        .into(),
                );
            };
            // Compare sparse maps on the original columns. This also protects
            // undecided cells without expanding the rows × columns product.
            let projected = cells.iter().filter(|(key, _)| columns.contains(*key));
            if row.cells.iter().ne(projected) {
                return Err("Keep existing cell decisions. Use Coordinator /edit with cell_edits to tick or untick cells.".into());
            }
        }
    }
    Ok(())
}

pub(super) fn apply(definition: &mut Definition, edits: &[MatrixCellEdit]) -> Result<(), String> {
    if edits.is_empty() {
        return Ok(());
    }
    let approved: BTreeSet<_> = definition
        .matrices
        .iter()
        .filter(|m| m.origin == Some(Origin::Approved))
        .map(|m| &m.key)
        .collect();
    for edit in edits {
        if matches!(
            edit.intent,
            Some(ProductIntent::NotApplicable | ProductIntent::Undecided)
        ) || edit.from == Some(CellIntent::NotApplicable)
        {
            return Err("Manage applicability and undecided cells in Spec Matrices.".into());
        }
        if approved.contains(&edit.matrix) {
            return Err("Edit approved matrices directly in Spec Matrices.".into());
        }
    }
    *definition = airstrike_core::matrix::edit_cells(definition, edits)?;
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
            "dimensions":[{"key":"role","values":["reader","editor","guest"]}],
            "actions":[{"key":"read"},{"key":"save"},{"key":"preview"}],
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
    fn agents_write_products_and_edit_only_the_addressed_properties() {
        let matrix = json!({"key":"compact","dimensions":["role"],"columns":["action:save"],"origin":"inferred",
            "product":{"default":"off","overrides":[{"config":{"role":"editor"},"cells":{
                "action:save":{"intent":"required","expected":{"text":"Save a copy"}}
            }}]}
        });
        let create = json!({"answer":"Define editing","changes":{"matrices":[matrix]}}).to_string();
        let current = parse(Specification, Edit, &create, &sample())
            .unwrap()
            .changes
            .unwrap();
        airstrike_core::validation::validate(&current).unwrap();
        let edit = json!({"answer":"Change one requirement","cell_edits":[{
            "matrix":"compact","config":{"role":"reader"},"column":"action:save","from":"off",
            "intent":"required","expected":{"text":"Refuse overwrite"}
        }]})
        .to_string();
        let saved = parse(Coordinator, Edit, &edit, &current)
            .unwrap()
            .changes
            .unwrap();
        let target = &saved.matrices[1];
        assert!(target.variants.is_empty());
        assert_eq!(target.product.as_ref().unwrap().overrides.len(), 2);
        assert!(parse(Coordinator, Edit, &edit, &saved).is_err());
        assert!(parse(Coordinator, Edit, &create, &saved).is_err());
        let stale = edit.replace("reader", "unknown");
        assert!(parse(Coordinator, Edit, &stale, &saved).is_err());
    }

    #[test]
    fn complete_replacements_cannot_lose_or_widen_existing_profiles() {
        let mut current = sample();
        let draft = &mut current.matrices[0];
        draft.origin = Some(Origin::Inferred);
        draft.values = serde_json::from_value(json!({"role":["reader","editor"]})).unwrap();
        draft.profiles = serde_json::from_value(json!([
            {"name":"Members","when":{"role":["reader","editor"]}}
        ]))
        .unwrap();
        let mut rename = serde_json::to_value(draft).unwrap();
        rename["name"] = json!("Documents");
        let revise = |revision| {
            let reply = json!({"answer":"Rename","changes":{"matrices":[revision]}}).to_string();
            parse(Coordinator, Edit, &reply, &current)
        };
        let saved = revise(rename.clone()).unwrap().changes.unwrap();
        assert_eq!(saved.matrices[0].profiles, current.matrices[0].profiles);
        airstrike_core::validation::validate(&saved).unwrap();
        for key in ["profiles", "values"] {
            let mut missing = rename.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(revise(missing).is_err());
        }
        rename["profiles"][0]["when"]["role"] = json!(["reader", "editor", "guest"]);
        assert!(revise(rename).is_err_and(|e| e.contains("profiles")));
    }

    #[test]
    fn agent_authored_profiles_enforce_the_same_combinations_as_direct_edits() {
        let current = sample();
        let propose = |role, value| {
            let reply = json!({"answer":"Add member access","changes":{"matrices":[{
                "key":"members","dimensions":["role"],"columns":["action:read"],
                "profiles":[{"when":{"role":["reader","editor"]}}],
                "variants":[{"config":{"role":value},"cells":{"action:read":"required"}}]
            }]}})
            .to_string();
            parse(role, Edit, &reply, &current)
                .unwrap()
                .changes
                .unwrap()
        };
        for role in [Coordinator, Specification] {
            let supported = propose(role, "reader");
            assert_eq!(supported.matrices[1].origin, Some(Origin::Inferred));
            assert_eq!(supported.matrices[1].profiles.len(), 1);
            let validate = |next: &Definition| {
                crate::validate_edit(airstrike_model::Access::Owner, &current, next)
            };
            validate(&supported).unwrap();
            let unsupported = propose(role, "guest");
            assert!(
                validate(&unsupported)
                    .unwrap_err()
                    .to_string()
                    .contains("does not match any supported profile")
            );
        }
    }

    #[test]
    fn a_whole_matrix_edit_cannot_remove_keys_or_change_existing_intent() {
        let mut current = sample();
        let draft = &mut current.matrices[0];
        draft.origin = Some(Origin::Inferred);
        draft.columns.push("action:preview".into());
        let draft = serde_json::to_value(draft).unwrap();
        airstrike_core::validation::validate(&current).unwrap();
        let reject = |revision| {
            let reply = json!({"answer":"Revise","changes":{"matrices":[revision]}}).to_string();
            for role in [Coordinator, Specification] {
                assert!(parse(role, Edit, &reply, &current).is_err());
            }
        };
        let mut fewer = draft.clone();
        fewer["columns"].as_array_mut().unwrap().pop();
        reject(fewer);
        let mut changed = draft.clone();
        changed["variants"][0]["config"]["role"] = json!("guest");
        reject(changed);
        for (index, cells) in [
            (0, json!({"action:save":"not_applicable"})),
            (0, json!({"action:read":"required","action:save":"off"})),
            (1, json!({"action:save":"required"})),
            (1, json!({"action:save":"off","action:read":"off"})),
            (1, json!({})),
        ] {
            let mut changed = draft.clone();
            changed["variants"][index]["cells"] = cells;
            reject(changed);
        }
    }

    #[test]
    fn explicit_matrix_corrections_can_rename_reorder_and_extend_a_draft() {
        let mut current = sample();
        current.matrices[0].origin = Some(Origin::Inferred);
        let mut next = current.matrices[0].clone();
        next.name = "Documents".into();
        next.columns.reverse();
        next.variants.reverse();
        next.columns.push("action:preview".into());
        next.variants[0]
            .cells
            .insert("action:preview".into(), CellIntent::Required);
        next.variants.push(
            serde_json::from_value(json!({
                "config":{"role":"guest"},"cells":{"action:save":"off"}
            }))
            .unwrap(),
        );
        let reply = json!({"answer":"Revise","changes":{"matrices":[next]}}).to_string();
        for (role, mode) in [
            (Coordinator, Discover),
            (Discovery, Discover),
            (Discovery, Edit),
        ] {
            assert!(parse(role, mode, &reply, &current).is_err());
        }
        let saved = parse(Coordinator, Edit, &reply, &current)
            .unwrap()
            .changes
            .unwrap();
        airstrike_core::validation::validate(&saved).unwrap();
        assert_eq!(saved.matrices, [next]);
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
