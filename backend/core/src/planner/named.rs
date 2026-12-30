//! Compile authored coverage from named matrices. A configuration may have
//! several sources but contributes each required behavior only once.
use super::{
    Matrix, Selection,
    configurations::slice_range,
    limits::Budget,
    obligations::{Column, matches},
};
use airstrike_model::{
    Behavior, CellIntent, CoordinateBuilder, CoordinateIndex, Coverage, Definition, Disposition,
    Expectation, Filters, Labels, SpecMatrix,
};
use std::collections::BTreeMap;

/// Only one row's decisions need to exist at a time. The flag records whether
/// a source requesting this column includes it on its own axis boundaries.
struct Row {
    config: Labels,
    required: BTreeMap<String, bool>,
}

struct Source<'a> {
    rows: BTreeMap<&'a Labels, &'a BTreeMap<String, CellIntent>>,
    edges: Vec<(&'a str, &'a str, &'a str)>,
}

impl<'a> Source<'a> {
    fn new(matrix: &'a SpecMatrix, def: &'a Definition, policy: Coverage) -> Self {
        let mut edges = Vec::new();
        if policy == Coverage::Boundary {
            for key in &matrix.dimensions {
                let dim = def.dimensions.iter().find(|d| d.key == *key).unwrap();
                let mut values = dim
                    .values
                    .iter()
                    .filter(|value| matrix.values.get(key).is_none_or(|set| set.contains(value)));
                let first = values.next().expect("validated nonempty domain");
                edges.push((
                    key.as_str(),
                    first.as_str(),
                    values.next_back().unwrap_or(first).as_str(),
                ));
            }
        }
        Self {
            rows: matrix
                .variants
                .iter()
                .map(|v| (&v.config, &v.cells))
                .collect(),
            edges,
        }
    }

    fn contribute(&self, row: &mut Row) {
        let boundary = self
            .edges
            .iter()
            .all(|&(key, first, last)| row.config[key] == first || row.config[key] == last);
        for (column, intent) in self.rows[&row.config] {
            if *intent == CellIntent::Required {
                *row.required.entry(column.clone()).or_default() |= boundary;
            }
        }
    }
}

struct Rows<'a> {
    index: CoordinateIndex<'a>,
    sources: Vec<Source<'a>>,
}

impl<'a> Rows<'a> {
    fn new(def: &'a Definition, selection: &Selection, narrow: bool) -> Result<Self, String> {
        let mut builder = CoordinateBuilder::new(&def.dimensions)?;
        let mut sources = Vec::new();
        for matrix in &def.matrices {
            // Filter before merging so one sheet cannot supply another's ticks.
            if selection.matrix.is_some_and(|key| key != matrix.key) {
                continue;
            }
            let id = sources.len();
            sources.push(Source::new(matrix, def, selection.policy));
            for variant in &matrix.variants {
                if !narrow || selection.matches(&variant.config) {
                    builder.point(id, &variant.config)?;
                }
            }
        }
        Ok(Self {
            index: builder.finish()?,
            sources,
        })
    }

    fn get(&self, ordinal: u64) -> Row {
        let (config, sources) = self
            .index
            .get(ordinal)
            .expect("ordinal within requested range");
        let mut row = Row {
            config,
            required: BTreeMap::new(),
        };
        for &i in sources {
            self.sources[i].contribute(&mut row);
        }
        row
    }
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
        for (column, &boundary) in &row.required {
            if let Some(key) = column.strip_prefix("behavior:") {
                *checks.entry(key).or_default() |= boundary;
            } else if let Some(key) = column.strip_prefix("action:") {
                let mut matched = false;
                for rule in self.by_action.get(key).into_iter().flatten() {
                    if rule.expectation != Expectation::NotApplicable
                        && matches(&rule.when, &row.config)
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
        let rows = Rows::new(def, selection, narrowed)?;
        let total = rows.index.total().unwrap_or(u64::MAX);
        let range = selection
            .slice
            .as_ref()
            .map(|request| slice_range(total, request))
            .transpose()?;
        let ordinals = range.as_ref().map_or(0..total, |r| r.first - 1..r.last);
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
        for ordinal in ordinals {
            let row = rows.get(ordinal);
            let columns = catalog.resolve(&row);
            if candidate
                .as_ref()
                .is_some_and(|keep| !keep(&row.config, &columns))
            {
                continue;
            }
            let start = result.obligations.len();
            if !result.append_row(
                def,
                selection,
                &row.config,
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
