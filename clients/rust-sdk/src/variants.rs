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
        return Err(format!("Invalid values for dimension '{key}'"));
    }
    Ok(())
}

/// Append missing valid combinations of this matrix's dimensions. Existing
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
        return Err("Too many dimensions".into());
    }
    let mut domains = BTreeMap::new();
    let mut axes = Vec::new();
    for key in &matrix.dimensions {
        let domain = def
            .dimensions
            .iter()
            .find(|d| d.key == *key)
            .ok_or_else(|| format!("Unknown dimension '{key}'"))?;
        let values = matrix.values.get(key).unwrap_or(&domain.values);
        let shared = domain.values.iter().map(String::as_str).collect();
        validate_values(key, values, &shared)?;
        if domains.insert(key, shared).is_some() {
            return Err(format!("Duplicate dimension '{key}'"));
        }
        axes.push((key.as_str(), values.as_slice()));
    }
    if matrix.values.keys().any(|key| !domains.contains_key(key)) {
        return Err("Subset refers to an unused dimension".into());
    }
    for profile in &matrix.profiles {
        for (key, values) in &profile.when {
            let shared = domains
                .get(key)
                .ok_or_else(|| format!("Profile refers to unused dimension '{key}'"))?;
            validate_values(key, values, shared)?;
        }
    }
    let profiles = MatrixProfiles::new(&matrix.profiles)?;
    if matrix
        .variants
        .iter()
        .any(|row| !profiles.matches(&row.config))
    {
        return Err("An existing variant is outside the matrix profiles".into());
    }
    // Discard profiles that cannot match the selected values, even when the
    // conflicting axis comes after a very large unconstrained prefix.
    let candidates = axes.iter().fold(profiles.all(), |set, &(key, values)| {
        profiles.narrow_to_any(set, key, values)
    });
    // Check each constraint when its last dimension is bound. A rule
    // involving another matrix's dimension cannot match these rows.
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
        const LIMIT: &str = "Too many combinations. Narrow the dimension values.";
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
            self.work = self.work.checked_sub(values.len()).ok_or(LIMIT)?;
            for value in values {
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
                .ok_or("New variants exceed 4 MiB. Narrow the dimension values.")?;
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
