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

/// Append supported Configurations from the matrix's selected Parameter values. Existing
/// rows retain their order and all decisions. `None` starts new cells undecided.
/// When profiles are present, a row must fit at least one complete profile.
/// Invalid combinations are pruned, while ordinary run exclusions remain visible.
pub fn generate_variants(
    def: &mut Definition,
    key: &str,
    default: Option<CellIntent>,
) -> Result<usize, String> {
    let matrix = def
        .matrices
        .iter_mut()
        .find(|m| m.key == key)
        .ok_or("Unknown Spec Matrix")?;
    if matrix.dimensions.len() > limits::DIMENSIONS {
        return Err("Too many parameters".into());
    }
    let mut domains = BTreeMap::new();
    let mut axes = Vec::new();
    for key in &matrix.dimensions {
        let domain = def
            .dimensions
            .iter()
            .find(|d| d.key == *key)
            .ok_or_else(|| format!("Unknown parameter '{key}'"))?;
        let values = matrix.values.get(key).unwrap_or(&domain.values);
        let shared = domain.values.iter().map(String::as_str).collect();
        validate_values(key, values, &shared)?;
        let order: BTreeMap<_, _> = values.iter().enumerate().map(|(i, v)| (v, i)).collect();
        if domains.insert(key, (shared, order)).is_some() {
            return Err(format!("Duplicate parameter '{key}'"));
        }
        axes.push((key.as_str(), values.as_slice()));
    }
    if matrix.values.keys().any(|key| !domains.contains_key(key)) {
        return Err("Subset refers to an unused parameter".into());
    }
    // Index each profile's local choices in matrix order. Once an earlier
    // axis picks a single profile, skip scanning every unrelated value.
    let mut choices = Vec::new();
    for profile in &matrix.profiles {
        let mut selected = BTreeMap::new();
        for (key, values) in &profile.when {
            let (shared, order) = domains
                .get(key)
                .ok_or_else(|| format!("Profile refers to unused parameter '{key}'"))?;
            validate_values(key, values, shared)?;
            let mut indices: Vec<_> = values
                .iter()
                .filter_map(|v| order.get(v).copied())
                .collect();
            if indices.len() < order.len() {
                indices.sort_unstable();
                selected.insert(key.as_str(), indices);
            }
        }
        choices.push(selected);
    }
    let profiles = MatrixProfiles::new(&matrix.profiles)?;
    if matrix
        .variants
        .iter()
        .any(|row| !profiles.matches(&row.config))
    {
        return Err("An existing configuration is outside the matrix profiles".into());
    }
    // Discard profiles that cannot match the selected values, even when the
    // conflicting axis comes after a very large unconstrained prefix.
    let candidates = axes.iter().fold(profiles.all(), |set, &(key, values)| {
        profiles.narrow_to_any(set, key, values)
    });
    // Check each constraint when its last parameter is bound. A rule
    // involving another matrix's parameter cannot match these rows.
    let mut constraints = vec![Vec::new(); axes.len() + 1];
    for rule in def.exclusions.iter().filter(|r| r.invalid) {
        if rule.when.keys().all(|dim| domains.contains_key(dim)) {
            let depth = matrix
                .dimensions
                .iter()
                .rposition(|dim| rule.when.contains_key(dim))
                .map_or(0, |index| index + 1);
            constraints[depth].push(&rule.when);
        }
    }
    let mut generator = Generator {
        axes,
        profiles,
        choices: &choices,
        constraints,
        prior: matrix.variants.iter().map(|v| &v.config).collect(),
        cells: default
            .map(|value| matrix.columns.iter().map(|c| (c.clone(), value)).collect())
            .unwrap_or_default(),
        rows: Vec::new(),
        work: 2_000_000,
        remaining: MAX_BYTES,
    };
    if !candidates.is_empty() {
        generator.visit(&mut Labels::new(), 0, candidates)?;
    }
    let count = generator.rows.len();
    if count > 0 {
        matrix.variants.extend(generator.rows);
        matrix.origin = Some(Origin::Manual);
    }
    Ok(count)
}

struct Generator<'a> {
    axes: Vec<(&'a str, &'a [String])>,
    profiles: MatrixProfiles<'a>,
    choices: &'a [BTreeMap<&'a str, Vec<usize>>],
    constraints: Vec<Vec<&'a Filters>>,
    prior: BTreeSet<&'a Labels>,
    cells: BTreeMap<String, CellIntent>,
    rows: Vec<MatrixVariant>,
    work: usize,
    remaining: usize,
}

impl Generator<'_> {
    fn visit(
        &mut self,
        config: &mut Labels,
        depth: usize,
        candidates: ProfileMatches,
    ) -> Result<(), String> {
        const LIMIT: &str = "Too many configurations. Narrow the parameter values.";
        self.work = self
            .work
            .checked_sub(self.constraints[depth].len())
            .ok_or(LIMIT)?;
        if self.constraints[depth].iter().any(|rule| {
            rule.iter()
                .all(|(dim, values)| values.contains(&config[dim]))
        }) {
            return Ok(());
        }
        if let Some(&(dim, values)) = self.axes.get(depth) {
            // Count rejected candidates too. A wide domain might yield no
            // rows even after millions of profile or constraint checks.
            let choices = candidates
                .single_index()
                .and_then(|i| self.choices.get(i)?.get(dim));
            let width = choices.map_or(values.len(), Vec::len);
            self.work = self.work.checked_sub(width).ok_or(LIMIT)?;
            for i in 0..width {
                let value = &values[choices.map_or(i, |positions| positions[i])];
                let supported = self.profiles.narrow(candidates, dim, value);
                if supported.is_empty() {
                    continue;
                }
                config.insert(dim.into(), value.clone());
                self.visit(config, depth + 1, supported)?;
            }
            config.remove(dim);
        } else if !self.prior.contains(config) {
            if self.prior.len() + self.rows.len() >= limits::MATRIX_VARIANTS {
                return Err(LIMIT.into());
            }
            let row = MatrixVariant {
                config: config.clone(),
                cells: self.cells.clone(),
            };
            let cost = serde_json::to_vec(&row).map_err(|e| e.to_string())?.len();
            self.remaining = self
                .remaining
                .checked_sub(cost)
                .ok_or("New configurations exceed 4 MiB. Narrow the parameter values.")?;
            self.rows.push(row);
        }
        Ok(())
    }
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
