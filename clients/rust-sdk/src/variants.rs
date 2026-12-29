use crate::{
    model::{definition_limits as limits, *},
    requirements::MAX_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};

/// Append missing valid combinations of this matrix's dimensions. Existing
/// rows retain their order and all decisions. `None` starts new cells undecided.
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
    let mut seen = BTreeSet::new();
    let mut axes = Vec::new();
    for key in &matrix.dimensions {
        if !seen.insert(key) {
            return Err(format!("Duplicate dimension '{key}'"));
        }
        let domain = def
            .dimensions
            .iter()
            .find(|d| d.key == *key)
            .ok_or_else(|| format!("Unknown dimension '{key}'"))?;
        let values = matrix.values.get(key).unwrap_or(&domain.values);
        let mut unique = BTreeSet::new();
        if values.is_empty()
            || values.len() > limits::DIMENSION_VALUES
            || values
                .iter()
                .any(|v| !unique.insert(v) || !domain.values.contains(v))
        {
            return Err(format!("Invalid values for dimension '{key}'"));
        }
        axes.push((key.as_str(), values.as_slice()));
    }
    if matrix.values.keys().any(|key| !seen.contains(key)) {
        return Err("Subset refers to an unused dimension".into());
    }
    // Check each constraint when its last dimension is bound. A rule
    // involving another matrix's dimension cannot match these rows.
    let mut constraints = vec![Vec::new(); axes.len() + 1];
    for rule in def.exclusions.iter().filter(|r| r.invalid) {
        if rule.when.keys().all(|dim| seen.contains(dim)) {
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
        constraints,
        prior: matrix.variants.iter().map(|v| &v.config).collect(),
        cells: default
            .map(|value| matrix.columns.iter().map(|c| (c.clone(), value)).collect())
            .unwrap_or_default(),
        rows: Vec::new(),
        visits: limits::MATRIX_VARIANTS * (matrix.dimensions.len() + 1),
        remaining: MAX_BYTES,
    };
    generator.visit(&mut Labels::new(), 0)?;
    let count = generator.rows.len();
    if count > 0 {
        matrix.variants.extend(generator.rows);
        matrix.origin = Some(Origin::Manual);
    }
    Ok(count)
}

struct Generator<'a> {
    axes: Vec<(&'a str, &'a [String])>,
    constraints: Vec<Vec<&'a Filters>>,
    prior: BTreeSet<&'a Labels>,
    cells: BTreeMap<String, CellIntent>,
    rows: Vec<MatrixVariant>,
    visits: usize,
    remaining: usize,
}

impl Generator<'_> {
    fn visit(&mut self, config: &mut Labels, depth: usize) -> Result<(), String> {
        const LIMIT: &str = "Too many combinations. Narrow the dimension values.";
        self.visits = self.visits.checked_sub(1).ok_or(LIMIT)?;
        if self.constraints[depth].iter().any(|rule| {
            rule.iter()
                .all(|(dim, values)| values.contains(&config[dim]))
        }) {
            return Ok(());
        }
        if let Some(&(dim, values)) = self.axes.get(depth) {
            for value in values {
                config.insert(dim.into(), value.clone());
                self.visit(config, depth + 1)?;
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
