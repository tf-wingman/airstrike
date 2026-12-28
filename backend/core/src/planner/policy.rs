use super::{MAX_ASSIGNMENTS, MAX_TRIAL_CHECKS, Matrix, Selection, obligations::matches, pairwise};
use airstrike_model::{
    Behavior, Coverage, Definition, Disposition, LaunchScope, Obligation, TestCase,
};
use std::collections::{BTreeMap, BTreeSet};

/// The direct request for each (configuration, case), indexed by behavior
/// column. Dependency expansion happens separately after policy selection.
#[derive(Default)]
pub struct CoverageSelection {
    pub cases: BTreeMap<(usize, usize), BTreeSet<usize>>,
    pub prerequisites: BTreeSet<(usize, usize)>,
    pub truncated: bool,
}

impl Matrix {
    pub fn select(
        &mut self,
        def: &Definition,
        scope: &LaunchScope,
        selection: &Selection,
    ) -> CoverageSelection {
        let mut result = CoverageSelection::default();
        if self.width == 0 || self.truncated {
            return result;
        }
        let mut implementations = BTreeMap::<_, BTreeSet<_>>::new();
        let mut host_omissions = BTreeSet::new();
        for (case, test) in def.cases.iter().enumerate() {
            if test.disabled || !selection.cases.contains(test.key.as_str()) {
                continue;
            }
            if !scope.host.is_empty() && !test.hosts.is_empty() && !test.hosts.contains(&scope.host)
            {
                host_omissions.extend(test.steps.iter().flat_map(|step| &step.behaviors));
                continue;
            }
            for step in &test.steps {
                for behavior in &step.behaviors {
                    implementations.entry(behavior).or_default().insert(case);
                }
            }
        }

        let policy = selection.policy;
        let mut requested = 0;
        for (column, behavior) in def.behaviors.iter().enumerate() {
            let cases = implementations.remove(&behavior.key).unwrap_or_default();
            let eligible: Vec<_> = cases
                .iter()
                .copied()
                .filter(|&i| by_tag(policy, behavior, &def.cases[i]))
                .collect();
            let mut rows = Vec::new();
            for (i, row) in self.obligations.chunks_exact_mut(self.width).enumerate() {
                let cell = &mut row[column];
                if cell.disposition != Disposition::Missing {
                    continue;
                }
                let matches_case = |&j: &usize| matches(&def.cases[j].when, &cell.config);
                let matched = eligible.iter().any(matches_case);
                if !matched
                    && (selection.cases_restricted || host_omissions.contains(&behavior.key))
                    && !cases.iter().any(matches_case)
                {
                    omit(cell, "Outside the selected cases or Host");
                } else if (policy == Coverage::Boundary && !boundary(def, cell))
                    || (!matched
                        && (matches!(policy, Coverage::Regression | Coverage::Change)
                            || (policy == Coverage::Risk && !behavior.critical)))
                {
                    omit(cell, "Outside the coverage policy");
                } else if matched {
                    rows.push(i);
                }
            }

            let interactions = (policy == Coverage::Pairwise).then(|| {
                let configs: Vec<_> = rows
                    .iter()
                    .map(|&row| &self.obligations[row * self.width + column].config)
                    .collect();
                pairwise(&configs, scope.seed)
            });
            for (candidate, i) in rows.into_iter().enumerate() {
                let cell = &mut self.obligations[i * self.width + column];
                if interactions
                    .as_ref()
                    .is_some_and(|chosen| !chosen.contains(&candidate))
                {
                    omit(cell, "Pairs covered by other rows");
                    continue;
                }
                for &case in &eligible {
                    if matches(&def.cases[case].when, &cell.config) {
                        result.cases.entry((i, case)).or_default().insert(column);
                        requested += 1;
                        if requested > MAX_TRIAL_CHECKS || result.cases.len() > MAX_ASSIGNMENTS {
                            return CoverageSelection {
                                truncated: true,
                                ..Default::default()
                            };
                        }
                    }
                }
            }
        }
        result
    }
}

fn omit(cell: &mut Obligation, reason: &str) {
    cell.disposition = Disposition::Unselected;
    cell.reason = reason.into();
}

fn by_tag(policy: Coverage, behavior: &Behavior, test: &TestCase) -> bool {
    let tagged = |tag: &str| test.tags.iter().any(|s| s == tag);
    match policy {
        Coverage::Regression => tagged("regression"),
        Coverage::Change => tagged("change"),
        Coverage::Risk => behavior.critical || tagged("risk"),
        _ => true,
    }
}

fn boundary(def: &Definition, cell: &Obligation) -> bool {
    def.dimensions.iter().all(|d| {
        let value = cell.config.get(&d.key);
        value == d.values.first() || value == d.values.last()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risk_and_regression_select_different_promises() {
        let mut behavior = Behavior::default();
        let test = TestCase {
            tags: vec!["regression".into()],
            ..Default::default()
        };
        assert!(by_tag(Coverage::Regression, &behavior, &test));
        assert!(!by_tag(Coverage::Change, &behavior, &test));
        assert!(!by_tag(Coverage::Risk, &behavior, &test));
        behavior.critical = true;
        assert!(by_tag(Coverage::Risk, &behavior, &test));
    }
}
