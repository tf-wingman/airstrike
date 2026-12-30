//! Compile only rows declared on named Spec Matrices. The same requirement
//! can have several sources. Keep those sources in the frozen definition,
//! but emit one obligation per behavior and configuration.
use super::{
    Matrix, Selection,
    configurations::slice_range,
    limits::Budget,
    obligations::{Column, matches},
};
use airstrike_model::{
    Behavior, CellIntent, Coverage, Definition, Disposition, Expectation, Filters, Labels,
};
use std::collections::BTreeMap;

/// The flag records whether any matrix requesting a column includes it at
/// a boundary of its own axis subsets. A different column may be interior.
struct Row<'a> {
    config: &'a Labels,
    required: BTreeMap<&'a str, bool>,
}

fn rows<'a>(def: &'a Definition, selection: &Selection, narrow: bool) -> Vec<Row<'a>> {
    // Preserve each dimension's authored value order for numbered slices.
    // Labels are already ordered by dimension key.
    let ranks: BTreeMap<_, BTreeMap<_, _>> = def
        .dimensions
        .iter()
        .map(|d| {
            (
                &d.key,
                d.values.iter().enumerate().map(|(i, v)| (v, i)).collect(),
            )
        })
        .collect();
    let mut rows = BTreeMap::new();
    for matrix in &def.matrices {
        // Filter before deduplicating rows. A matching configuration on
        // another sheet cannot supply a tick, a boundary or a prerequisite.
        if selection.matrix.is_some_and(|key| key != matrix.key) {
            continue;
        }
        let mut edges = BTreeMap::new();
        if selection.policy == Coverage::Boundary {
            for dim in &matrix.dimensions {
                let domain = &ranks[dim];
                let limits = if let Some(values) = matrix.values.get(dim) {
                    values
                        .iter()
                        .map(|v| domain[v])
                        .fold((usize::MAX, 0), |(lo, hi), v| (lo.min(v), hi.max(v)))
                } else {
                    (0, domain.len() - 1)
                };
                edges.insert(dim, limits);
            }
        }
        for variant in &matrix.variants {
            if narrow && !selection.matches(&variant.config) {
                continue;
            }
            let key: Vec<_> = variant
                .config
                .iter()
                .map(|(dim, value)| (dim, ranks[dim][value]))
                .collect();
            let boundary = selection.policy != Coverage::Boundary
                || key.iter().all(|(dim, rank)| {
                    let (first, last) = edges[dim];
                    *rank == first || *rank == last
                });
            let row = rows.entry(key).or_insert_with(|| Row {
                config: &variant.config,
                required: BTreeMap::new(),
            });
            for (column, intent) in &variant.cells {
                if *intent == CellIntent::Required {
                    *row.required.entry(column).or_default() |= boundary;
                }
            }
        }
    }
    rows.into_values().collect()
}

/// Index the authored columns once. Never expand a matrix across axes or
/// actions that belong only to other matrices.
struct Catalog<'a> {
    actions: BTreeMap<&'a str, Column<'a>>,
    behaviors: BTreeMap<&'a str, Column<'a>>,
    by_action: BTreeMap<&'a str, Vec<&'a Behavior>>,
}

impl<'a> Catalog<'a> {
    fn new(def: &'a Definition) -> Self {
        let mut catalog = Self {
            actions: def
                .actions
                .iter()
                .map(|a| (a.key.as_str(), Column::action(a)))
                .collect(),
            behaviors: BTreeMap::new(),
            by_action: BTreeMap::new(),
        };
        for rule in &def.behaviors {
            let column = catalog.actions[rule.action.as_str()].with_behavior(rule);
            catalog.behaviors.insert(&rule.key, column);
            catalog
                .by_action
                .entry(&rule.action)
                .or_default()
                .push(rule);
        }
        catalog
    }

    fn resolve(&self, row: &Row) -> Vec<(&Column<'a>, bool)> {
        let mut checks = BTreeMap::new();
        let mut gaps = Vec::new();
        for (&column, &boundary) in &row.required {
            if let Some(key) = column.strip_prefix("behavior:") {
                *checks.entry(key).or_default() |= boundary;
            } else if let Some(key) = column.strip_prefix("action:") {
                let mut matched = false;
                for rule in self.by_action.get(key).into_iter().flatten() {
                    if rule.expectation != Expectation::NotApplicable
                        && matches(&rule.when, row.config)
                    {
                        *checks.entry(rule.key.as_str()).or_default() |= boundary;
                        matched = true;
                    }
                }
                if !matched {
                    gaps.push((&self.actions[key], boundary));
                }
            }
        }
        checks
            .into_iter()
            .map(|(key, boundary)| (&self.behaviors[key], boundary))
            .chain(gaps)
            .collect()
    }
}

/// If the complete set of tables exceeded the preview budget, retain every
/// row with a candidate in scope. Keep each included row intact so a case
/// can still require checks outside the direct Campaign selection.
fn candidate_rows<'a>(
    def: &'a Definition,
    selection: &'a Selection,
) -> impl Fn(&Labels, &[(&Column, bool)]) -> bool {
    let mut cases = BTreeMap::<&str, Vec<&Filters>>::new();
    if selection.cases_restricted {
        for case in &def.cases {
            if !case.disabled && selection.cases.contains(case.key.as_str()) {
                for name in case.steps.iter().flat_map(|step| &step.behaviors) {
                    cases.entry(name).or_default().push(&case.when);
                }
            }
        }
    }
    move |config, columns| {
        columns
            .iter()
            .filter_map(|(column, _)| column.behavior)
            .any(|b| {
                selection.behaviors.contains(b.key.as_str())
                    && (!selection.cases_restricted
                        || cases.get(b.key.as_str()).is_some_and(|filters| {
                            filters.iter().any(|filter| matches(filter, config))
                        }))
            })
    }
}

impl Matrix {
    pub(super) fn named(
        def: &Definition,
        selection: &Selection,
        narrow: bool,
    ) -> Result<Self, String> {
        let narrowed = narrow || selection.slice.is_some();
        let rows = rows(def, selection, narrowed);
        let range = selection
            .slice
            .as_ref()
            .map(|request| slice_range(rows.len() as u64, request))
            .transpose()?;
        let rows = match &range {
            Some(r) => &rows[r.first as usize - 1..r.last as usize],
            None => rows.as_slice(),
        };
        let mut result = Self {
            narrowed,
            range,
            ..Self::default()
        };
        let catalog = Catalog::new(def);
        let mut budget = Budget::new();
        budget.account(def)?;
        let candidate =
            (narrow && selection.filters_columns(def)).then(|| candidate_rows(def, selection));
        for row in rows {
            let columns = catalog.resolve(row);
            if candidate
                .as_ref()
                .is_some_and(|keep| !keep(row.config, &columns))
            {
                continue;
            }
            let start = result.obligations.len();
            if !result.append_row(
                def,
                selection,
                row.config,
                columns.iter().map(|&(column, _)| column),
                &mut budget,
            ) {
                break;
            }
            for (cell, (_, boundary)) in result.obligations[start..].iter_mut().zip(columns) {
                // A tick is a promise even when a rule is still missing.
                // Keep that gap visible instead of hiding the requirement.
                if cell.disposition == Disposition::NotApplicable
                    || (cell.disposition == Disposition::Unspecified && cell.behavior.is_empty())
                {
                    cell.disposition = Disposition::Unspecified;
                    cell.reason = "No applicable expectation for this required cell".into();
                } else if !boundary && cell.disposition == Disposition::Missing {
                    cell.disposition = Disposition::Unselected;
                    cell.reason = "Outside the matrix boundaries".into();
                }
            }
        }
        Ok(result)
    }
}
