use crate::{Budget, Obligation, Plan, reconcile, unique};
use std::{cmp::Reverse, collections::BTreeMap};

fn unsupported(row: &Obligation) -> String {
    let Some(boundary) = airstrike_methods::implementation(&row.implementation) else {
        return "No recognized implementation was selected.".into();
    };
    if row.method.is_empty() {
        return "A testing method is missing.".into();
    }
    if !boundary.methods.contains(&row.method) {
        return format!(
            "{} does not support the {} method.",
            boundary.title, row.method
        );
    }
    let problem = if row.observations.is_empty() {
        "No observation capability was specified.".into()
    } else {
        let missing: Vec<_> = row
            .observations
            .iter()
            .filter(|id| !boundary.observations.contains(id))
            .map(String::as_str)
            .collect();
        format!("{} cannot observe {}.", boundary.title, missing.join(", "))
    };
    format!(
        "{problem} Supported observations are {}.",
        boundary.observations.join(", ")
    )
}

impl Obligation {
    /// The run can recognize this generated note and report the structured
    /// decision once. Independent notes in the plan remain separate.
    pub fn selection_gap(&self) -> Option<String> {
        if self.selected || (!self.required && self.decision == "exclude") {
            return None;
        }
        let status = if self.required {
            "Required work missing"
        } else {
            "Omitted"
        };
        Some(format!(
            "{status} for {} ({}). {}",
            self.id, self.operation_id, self.selection_reason
        ))
    }
}

/// Rank the complete proposal set. This function does not call an agent or run a test.
/// A missing price cannot consume the remaining allowance implicitly.
pub fn select(
    source_revision: &str,
    test_revision: &str,
    max_cases: usize,
    runner_secs: u64,
    proposals: Vec<Obligation>,
    mut gaps: Vec<String>,
) -> Plan {
    let mut obligations = reconcile(proposals);
    let mut budget = Budget {
        max_cases,
        runner_secs,
        estimated_secs: 0,
        unpriced: 0,
    };
    let mut ranks = BTreeMap::<_, BTreeMap<String, Vec<usize>>>::new();
    let mut required_obligations = vec![];
    for (i, row) in obligations.iter_mut().enumerate() {
        if row.required {
            required_obligations.push(row.id.clone());
        }
        if row.decision != "include" {
            row.selection_reason = format!("{} — {}", row.decision, row.reason);
        } else if !row.supported() {
            row.selection_reason = unsupported(row);
        } else if row.estimate_secs.unwrap_or(0) == 0 {
            budget.unpriced += 1;
            row.selection_reason = "No runner time estimate or explicit allowance.".into();
        } else {
            let rank = Reverse((row.required, row.consequence, row.direct_impact));
            ranks
                .entry(rank)
                .or_default()
                .entry(row.family_key())
                .or_default()
                .push(i);
        }
    }

    let mut selected = vec![];
    let mut reserved = BTreeMap::<String, u64>::new();
    for families in ranks.into_values() {
        // At equal priority prefer a procedure that covers more missing observations.
        // Charge only the remaining family cost if a higher priority paid for setup.
        let mut work: Vec<_> = families.into_iter().collect();
        work.sort_by_cached_key(|(family, rows)| {
            let price = rows
                .iter()
                .filter_map(|&i| obligations[i].estimate_secs)
                .max()
                .unwrap_or(0);
            let extra = price.saturating_sub(*reserved.get(family).unwrap_or(&0));
            (Reverse(rows.len()), extra, obligations[rows[0]].id.clone())
        });
        for (family, rows) in work {
            for i in rows {
                let row = &mut obligations[i];
                let price = row.estimate_secs.unwrap_or(0);
                let paid = reserved.get(&family);
                let extra = price.saturating_sub(*paid.unwrap_or(&0));
                if paid.is_none() && reserved.len() >= max_cases {
                    row.selection_reason = format!("Case limit of {max_cases} families reached.");
                } else if extra > runner_secs - budget.estimated_secs {
                    row.selection_reason = format!(
                        "Needs {extra} more runner seconds including cleanup. Only {} remain.",
                        runner_secs - budget.estimated_secs
                    );
                } else {
                    row.selected = true;
                    row.selection_reason = format!(
                        "{} with consequence {}/5. Reserve {extra} additional runner seconds.",
                        if row.required { "Required" } else { "Optional" },
                        row.consequence
                    );
                    budget.estimated_secs += extra;
                    reserved.insert(family.clone(), price.max(*paid.unwrap_or(&0)));
                    selected.push(row.id.clone());
                }
            }
        }
    }
    gaps.extend(obligations.iter().filter_map(Obligation::selection_gap));
    Plan {
        schema_version: 1,
        source_revision: source_revision.into(),
        inputs_sha256: None,
        test_revision: test_revision.into(),
        catalog_version: airstrike_methods::VERSION,
        budget,
        obligations,
        selected,
        required_obligations,
        gaps: unique(gaps),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(op: &str, price: u64) -> Obligation {
        Obligation {
            operation_id: op.into(),
            decision: "include".into(),
            method: "example".into(),
            implementation: "direct".into(),
            observations: vec!["return".into()],
            consequence: 3,
            estimate_secs: Some(price),
            ..Default::default()
        }
    }

    #[test]
    fn select_required_first_and_report_shortfalls() {
        let mut needed = example("required", 4);
        needed.consequence = 1;
        needed.required = true;
        let mut expensive = example("over", 5);
        expensive.required = true;
        let mut optional = example("optional", 1);
        optional.consequence = 5;
        let plan = select(
            "s",
            "t",
            2,
            4,
            vec![optional, expensive, needed.clone()],
            vec![],
        );
        assert_eq!(plan.selected, [needed.identity()]);
        assert_eq!(plan.budget.estimated_secs, 4);
        assert_eq!(plan.required_obligations.len(), 2);
        assert_eq!(plan.gaps.len(), 2);
        assert!(
            plan.gaps
                .iter()
                .any(|g| g.contains("Required work missing") && g.contains("over"))
        );
    }

    #[test]
    fn optional_order_is_stable_under_input_permutation() {
        let mut costly = example("impact", 9);
        costly.direct_impact = true;
        let mut important = example("priority", 20);
        important.consequence = 4;
        let mut pair = example("two observations", 7);
        let first = pair.clone();
        pair.observation = "again".into();
        let cheap = example("cheap", 1);
        let mut input = vec![
            cheap.clone(),
            pair.clone(),
            important.clone(),
            first.clone(),
            costly.clone(),
            example("last", 4),
        ];
        let a = select("s", "t", 4, 40, input.clone(), vec![]);
        input.reverse();
        let b = select("s", "t", 4, 40, input, vec![]);
        assert_eq!(a, b);
        let mut shared = [first.identity(), pair.identity()];
        shared.sort();
        assert_eq!(
            a.selected,
            [
                important.identity(),
                costly.identity(),
                shared[0].clone(),
                shared[1].clone(),
                cheap.identity()
            ]
        );
        assert_eq!(a.budget.estimated_secs, 37);
        assert!(a.gaps[0].contains("Case limit"));
    }

    #[test]
    fn extra_rows_do_not_block_required_work_or_double_charge_setup() {
        let mut required = example("set", 3);
        required.required = true;
        let mut extra = example("set", 5);
        extra.variant = "second".into();
        let mut blocked = example("set", 10);
        blocked.variant = "third".into();
        let plan = select(
            "s",
            "t",
            1,
            5,
            vec![extra, required.clone(), blocked],
            vec![],
        );
        assert_eq!(plan.selected[0], required.identity());
        assert_eq!(plan.selected.len(), 2);
        assert_eq!(plan.budget.estimated_secs, 5);
        assert_eq!(plan.gaps.len(), 1);
    }

    #[test]
    fn omitted_cli_check_identifies_only_the_missing_capability() {
        let mut cli = example("command", 1);
        cli.implementation = "cli".into();
        cli.observations = vec!["output".into(), "return".into()];
        let plan = select("s", "t", 1, 1, vec![cli], vec![]);
        assert!(plan.selected.is_empty());
        assert!(plan.gaps[0].contains("cannot observe return."));
        assert!(plan.gaps[0].contains("Supported observations are output"));
    }

    #[test]
    fn omit_conflicts_exclusions_and_unsupported_or_unpriced_work() {
        let mut disputed = example("disputed", 2);
        let old = disputed.clone();
        disputed.expected = "missing".into();
        let mut unpriced = example("unknown", 2);
        unpriced.estimate_secs = None;
        let mut wrong_method = example("wrong", 1);
        wrong_method.observations = vec!["installation".into()];
        let mut excluded = example("outside", 1);
        excluded.decision = "exclude".into();
        let plan = select(
            "s",
            "t",
            10,
            100,
            vec![disputed, old, unpriced, wrong_method, excluded],
            vec![],
        );
        assert!(plan.selected.is_empty());
        assert_eq!(plan.obligations.len(), 4);
        assert_eq!(plan.gaps.len(), 3);
        assert_eq!(plan.budget.unpriced, 1);
        assert_eq!(plan.budget.estimated_secs, 0);
    }
}
