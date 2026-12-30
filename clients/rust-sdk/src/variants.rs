use crate::{
    model::{definition_limits as limits, *},
    requirements::MAX_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};

/// Append a limited set of handpicked rows. For full products use generate_product.
pub fn generate_variants(
    def: &mut Definition,
    key: &str,
    default: Option<CellIntent>,
) -> Result<usize, String> {
    let i = def
        .matrices
        .iter()
        .position(|m| m.key == key)
        .ok_or("Unknown Spec Matrix")?;
    let matrix = &def.matrices[i];
    if matrix.product.is_some() {
        return Err("This matrix already includes every supported configuration".into());
    }
    let index = supported_coordinates(def, matrix)?;
    let profiles = MatrixProfiles::new(&matrix.profiles)?;
    if matrix
        .variants
        .iter()
        .any(|row| !profiles.matches(&row.config))
    {
        return Err("An existing configuration is outside the matrix profiles".into());
    }
    let limit =
        "Too many handpicked configurations. Use a Cartesian product or narrow the selection.";
    let total = index
        .total()
        .filter(|n| *n <= limits::MATRIX_VARIANTS as u64)
        .ok_or(limit)?;
    let prior: BTreeSet<_> = matrix.variants.iter().map(|v| &v.config).collect();
    let cells: BTreeMap<_, _> = default
        .map(|value| matrix.columns.iter().map(|c| (c.clone(), value)).collect())
        .unwrap_or_default();
    let mut rows = Vec::new();
    let mut remaining = MAX_BYTES;
    for n in 0..total {
        let config = index.get(n).ok_or("Missing configuration")?.0;
        if prior.contains(&config) {
            continue;
        }
        if matrix.variants.len() + rows.len() >= limits::MATRIX_VARIANTS {
            return Err(limit.into());
        }
        let row = MatrixVariant {
            config,
            cells: cells.clone(),
        };
        let cost = serde_json::to_vec(&row).map_err(|e| e.to_string())?.len();
        remaining = remaining
            .checked_sub(cost)
            .ok_or("New configurations exceed 4 MiB. Narrow the parameter values.")?;
        rows.push(row);
    }
    let count = rows.len();
    if count > 0 {
        def.matrices[i].variants.extend(rows);
        def.matrices[i].origin = Some(Origin::Manual);
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Definition {
        serde_json::from_value(serde_json::json!({
            "dimensions":[
                {"key":"unused","values":["one","two"]},
                {"key":"os","values":["linux","mac","bsd"]},
                {"key":"role","values":["viewer","editor"]}
            ],
            "exclusions":[
                {"when":{"os":["mac"],"role":["viewer"]},"invalid":true},
                {"when":{"os":["linux"],"role":["editor"]},"invalid":false},
                {"when":{"unused":["one"]},"invalid":true}
            ],
            "matrices":[{"key":"editing","dimensions":["os","role"],"columns":["action:save"],
                "values":{"os":["linux","mac"]},"variants":[
                    {"config":{"os":"mac","role":"editor"},"cells":{"action:save":"off"}}
                ]},{"key":"bare","columns":["action:edit"]}]
        }))
        .unwrap()
    }

    #[test]
    fn product_preserves_all_existing_decisions_and_stays_compact_as_domains_grow() {
        let mut def = fixture();
        let m = &mut def.matrices[0];
        m.columns.push("action:open".into());
        let first = m.variants[0].clone();
        assert_eq!(
            generate_product(&mut def, "editing", Some(CellIntent::Required)).unwrap(),
            2
        );
        let m = &def.matrices[0];
        assert!(m.variants.is_empty());
        assert_eq!(*m.saved_row(&def, &first.config).unwrap().1, first);
        assert_eq!(m.totals(&def).unwrap().required, 4);
        def.matrices[0].values.clear();
        assert_eq!(def.matrices[0].totals(&def).unwrap().required, 8);
        assert_eq!(generate_product(&mut def, "editing", None).unwrap(), 0);
        assert!(generate_variants(&mut def, "editing", None).is_err());
        let m = &mut def.matrices[1];
        for i in 0..6 {
            let key = format!("d{i}");
            m.dimensions.push(key.clone());
            def.dimensions.push(Dimension {
                key,
                values: (0..10).map(|v| v.to_string()).collect(),
                ..Default::default()
            });
        }
        assert_eq!(generate_product(&mut def, "bare", None).unwrap(), 1_000_000);
        assert!(serde_json::to_vec(&def.matrices[1]).unwrap().len() < 512);
    }

    #[test]
    fn scoped_generation_reuses_user_decisions_and_skips_only_invalid_rows() {
        let mut def = fixture();
        let original = def.matrices[0].variants[0].clone();
        assert_eq!(
            generate_variants(&mut def, "editing", Some(CellIntent::Required)).unwrap(),
            2
        );
        let rows = &def.matrices[0].variants;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], original);
        assert_eq!(rows[1].config["role"], "viewer");
        assert_eq!(rows[2].config["role"], "editor");
        assert!(
            rows[1..].iter().all(|row| row.config["os"] == "linux"
                && row.cells["action:save"] == CellIntent::Required)
        );
        def.matrices[0].dimensions.reverse();
        let saved = def.clone();
        assert_eq!(
            generate_variants(&mut def, "editing", Some(CellIntent::Off)).unwrap(),
            0
        );
        assert_eq!(saved, def);
        assert_eq!(generate_variants(&mut def, "bare", None).unwrap(), 1);
        assert_eq!(def.matrices[1].variants, [MatrixVariant::default()]);
        assert_eq!(generate_variants(&mut def, "bare", None).unwrap(), 0);
    }

    #[test]
    fn overlapping_profiles_keep_axis_order_and_skip_only_invalid_combinations() {
        let mut def = fixture();
        let matrix = &mut def.matrices[0];
        matrix.profiles = serde_json::from_value(serde_json::json!([
            {"when": {"role":["editor"], "os":["mac","linux"]}},
            {"when": {"os":["mac","bsd"]}},
            {"when": {"role":["editor"]}}
        ]))
        .unwrap();
        let saved = matrix.variants[0].clone();
        // mac/viewer is invalid. linux/editor is excluded from execution
        // but remains part of the table. bsd is outside the local subset.
        assert_eq!(
            generate_variants(&mut def, "editing", Some(CellIntent::Off)).unwrap(),
            1
        );
        let matrix = &mut def.matrices[0];
        assert_eq!(matrix.variants[0], saved);
        assert_eq!(matrix.variants[1].config["os"], "linux");
        assert_eq!(matrix.variants[1].config["role"], "editor");
        assert_eq!(matrix.variants[1].cells["action:save"], CellIntent::Off);
        matrix.values.clear();
        assert_eq!(generate_variants(&mut def, "editing", None).unwrap(), 2);
        let rows = &def.matrices[0].variants;
        assert_eq!(rows[2].config["os"], "bsd");
        assert_eq!(rows[2].config["role"], "viewer");
        assert_eq!(rows[3].config["os"], "bsd");
        assert_eq!(rows[3].config["role"], "editor");
        let before = def.clone();
        assert_eq!(generate_variants(&mut def, "editing", None).unwrap(), 0);
        assert_eq!(def, before);
    }

    #[test]
    fn sparse_profiles_prune_large_products_and_incompatible_local_subsets() {
        let mut def = fixture();
        let matrix = &mut def.matrices[1];
        let mut when = Filters::new();
        for i in 0..48 {
            let key = format!("d{i}");
            def.dimensions.push(Dimension {
                key: key.clone(),
                values: vec!["zero".into(), "one".into()],
                ..Default::default()
            });
            matrix.dimensions.push(key.clone());
            when.insert(key, vec!["one".into()]);
        }
        matrix.profiles.push(MatrixProfile {
            name: "Only ones".into(),
            when,
        });
        assert_eq!(generate_variants(&mut def, "bare", None).unwrap(), 1);
        let matrix = &mut def.matrices[1];
        assert!(matrix.variants[0].config.values().all(|s| s == "one"));
        matrix.variants.clear();
        matrix.profiles[0].when.retain(|key, _| key == "d47");
        matrix.values.insert("d47".into(), vec!["zero".into()]);
        assert_eq!(generate_variants(&mut def, "bare", None).unwrap(), 0);
    }

    #[test]
    fn a_billion_candidates_collapse_to_the_supported_rows_in_matrix_order() {
        let mut def = fixture();
        let matrix = &mut def.matrices[1];
        let values: Vec<_> = (0..limits::MATRIX_PROFILES)
            .map(|i| i.to_string())
            .collect();
        for key in ["machine", "os-version", "package"] {
            matrix.dimensions.push(key.into());
            def.dimensions.push(Dimension {
                key: key.into(),
                values: values.clone(),
                ..Default::default()
            });
        }
        for v in values.iter().rev() {
            matrix.profiles.push(MatrixProfile {
                when: [
                    ("machine".into(), vec![v.clone()]),
                    ("os-version".into(), vec![v.clone()]),
                    ("package".into(), vec!["2".into(), "1".into()]),
                ]
                .into(),
                ..Default::default()
            });
        }
        let added = generate_variants(&mut def, "bare", None).unwrap();
        assert_eq!(added, 2 * values.len());
        let (pairs, rest) = def.matrices[1].variants.as_chunks::<2>();
        assert!(rest.is_empty());
        for (id, pair) in values.iter().zip(pairs) {
            for row in pair {
                assert_eq!(&row.config["machine"], id);
                assert_eq!(&row.config["os-version"], id);
            }
            assert_eq!(pair[0].config["package"], "1");
            assert_eq!(pair[1].config["package"], "2");
        }
    }

    #[test]
    fn invalid_profiles_do_not_widen_or_partially_edit_the_matrix() {
        for when in [
            serde_json::json!({}),
            serde_json::json!({"unused":["one"]}),
            serde_json::json!({"os":["typo"]}),
            serde_json::json!({"role":["viewer","viewer"]}),
            serde_json::json!({"os":["linux"]}), // excludes the saved mac row
        ] {
            let mut def = fixture();
            def.matrices[0].profiles.push(MatrixProfile {
                name: "Invalid".into(),
                when: serde_json::from_value(when).unwrap(),
            });
            let before = def.clone();
            assert!(generate_variants(&mut def, "editing", None).is_err());
            assert_eq!(def, before);
        }
    }

    #[test]
    fn invalid_subsets_and_unbounded_generation_cannot_partially_mutate_a_table() {
        let mut def = fixture();
        def.matrices[0]
            .values
            .get_mut("os")
            .unwrap()
            .push("typo".into());
        assert!(generate_variants(&mut def, "editing", None).is_err());
        for i in 0..32 {
            let key = format!("d{i}");
            def.dimensions.push(Dimension {
                key: key.clone(),
                values: vec!["zero".into(), "one".into()],
                ..Default::default()
            });
            def.matrices[1].dimensions.push(key);
        }
        let before = def.clone();
        assert!(generate_variants(&mut def, "bare", None).is_err());
        assert_eq!(def, before);
    }
}
