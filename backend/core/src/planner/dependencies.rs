use super::{CoverageSelection, MAX_ASSIGNMENTS, Matrix, obligations::matches};
use airstrike_model::Definition;
use std::collections::{BTreeMap, btree_map::Entry};

impl CoverageSelection {
    /// Include prerequisites even when they lie outside a Campaign's case
    /// selector. A dependency cannot escape its parent's configuration.
    pub fn include_prerequisites(
        &mut self,
        def: &Definition,
        matrix: &Matrix,
    ) -> Result<(), String> {
        let cases: BTreeMap<_, _> = def
            .cases
            .iter()
            .enumerate()
            .map(|(i, test)| (test.key.as_str(), i))
            .collect();
        let mut pending: Vec<_> = self.cases.keys().copied().collect();
        while let Some((row, idx)) = pending.pop() {
            let config = &matrix.obligations[row * matrix.width].config;
            let test = &def.cases[idx];
            for name in &test.requires {
                let &parent = cases
                    .get(name.as_str())
                    .ok_or("Unknown prerequisite case")?;
                let required = &def.cases[parent];
                if required.disabled || !matches(&required.when, config) {
                    return Err(format!(
                        "Case '{}' needs '{}' enabled in the same configuration",
                        test.key, name
                    ));
                }
                self.prerequisites.insert((row, parent));
                if let Entry::Vacant(entry) = self.cases.entry((row, parent)) {
                    entry.insert(Default::default());
                    pending.push((row, parent));
                    if self.cases.len() > MAX_ASSIGNMENTS {
                        self.truncated = true;
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Obligation, TestCase};

    #[test]
    fn shared_prerequisites_run_once_and_must_match_the_configuration() {
        let case = |key: &str, requires: &[&str]| TestCase {
            key: key.into(),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let mut def = Definition {
            cases: vec![case("a", &["b", "c"]), case("b", &["c"]), case("c", &[])],
            ..Default::default()
        };
        let matrix = Matrix {
            width: 1,
            obligations: vec![Obligation::default()],
            ..Matrix::default()
        };
        let mut work = CoverageSelection::default();
        work.cases.insert((0, 0), Default::default());
        work.include_prerequisites(&def, &matrix).unwrap();
        assert_eq!(work.cases.len(), 3);
        assert_eq!(work.prerequisites.len(), 2);
        def.cases[2].when.insert("os".into(), vec!["linux".into()]);
        assert!(work.include_prerequisites(&def, &matrix).is_err());
    }
}
