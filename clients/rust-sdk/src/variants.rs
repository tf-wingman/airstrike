use crate::{
    model::{definition_limits as limits, *},
    requirements::MAX_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};

fn validate_values(key: &str, values: &[String], domain: &BTreeSet<&str>) -> Result<(), String> {
    let mut unique = BTreeSet::new();
    if values.is_empty()
        || values.len() > limits::DIMENSION_VALUES
        || values
            .iter()
            .any(|v| !unique.insert(v) || !domain.contains(v.as_str()))
    {
        return Err(format!("Invalid values for parameter '{key}'"));
    }
    Ok(())
}

// Use the planner's coordinate order and profile semantics, including for
// explicit picks. Validate draft domains before touching the definition.
fn supported<'a>(def: &'a Definition, matrix: &SpecMatrix) -> Result<CoordinateIndex<'a>, String> {
    let mut domains = BTreeMap::new();
    for key in &matrix.dimensions {
        let domain = def
            .dimensions
            .iter()
            .find(|d| &d.key == key)
            .ok_or_else(|| format!("Unknown parameter '{key}'"))?;
        domains.insert(
            key,
            domain
                .values
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
        );
    }
    MatrixProfiles::new(&matrix.profiles)?;
    for filter in std::iter::once(&matrix.values).chain(matrix.profiles.iter().map(|p| &p.when)) {
        for (key, values) in filter {
            validate_values(
                key,
                values,
                domains.get(key).ok_or("Unused matrix parameter")?,
            )?;
        }
    }
    let mut builder = CoordinateBuilder::new(&def.dimensions)?;
    builder.product(0, matrix, &def.exclusions, &Filters::new())?;
    builder.finish()
}

/// Include every supported configuration. Existing picks keep even their
/// undecided cells. Added configurations inherit the requested default.
pub fn generate_product(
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
    let index = supported(def, matrix)?;
    if let Some(product) = &matrix.product {
        if product
            .overrides
            .keys()
            .any(|config| !index.contains(config))
        {
            return Err(
                "An override is outside the new matrix. Review it before changing the domain."
                    .into(),
            );
        }
        return Ok(0);
    }
    let total = index
        .total()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("Narrow the selection to count the new configurations")?;
    let mut product = MatrixProduct {
        default: default.into(),
        ..Default::default()
    };
    let mut remaining = MAX_BYTES;
    let mut seen = BTreeSet::new();
    let known: BTreeSet<_> = matrix.columns.iter().collect();
    for row in &matrix.variants {
        if !index.contains(&row.config)
            || !seen.insert(&row.config)
            || row.cells.keys().any(|c| !known.contains(c))
        {
            return Err(
                "Review existing configurations and columns before generating the product".into(),
            );
        }
        if default.is_none() {
            for (column, &intent) in &row.cells {
                product.set_intent(&row.config, column, Some(intent));
            }
        } else {
            for column in &matrix.columns {
                product.set_intent(&row.config, column, row.cells.get(column).copied());
            }
        }
        if let Some(cells) = product.overrides.get(&row.config) {
            let size = serde_json::to_vec(&(&row.config, cells))
                .map_err(|e| e.to_string())?
                .len();
            remaining = remaining
                .checked_sub(size)
                .ok_or("Overrides exceed 4 MiB. Choose a different default.")?;
        }
    }
    let added = total
        .checked_sub(matrix.variants.len())
        .ok_or("Too many existing configurations")?;
    let matrix = &mut def.matrices[i];
    matrix.variants.clear();
    matrix.product = Some(product);
    matrix.origin = Some(Origin::Manual);
    Ok(added)
}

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
    let index = supported(def, matrix)?;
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
