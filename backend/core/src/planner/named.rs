//! Compile authored coverage from named matrices. A configuration may have
//! several sources but contributes each required behavior only once.
use super::{
    MAX_OBLIGATIONS, Matrix, Selection,
    configurations::slice_range,
    limits::Budget,
    obligations::{Column, matches},
};
use airstrike_model::{
    Behavior, CellExpectation, CellIntent, CoordinateBuilder, CoordinateIndex, Coverage,
    Definition, Disposition, Expectation, Filters, Labels, MatrixProduct, ProductIntent,
    SpecMatrix,
};
use std::collections::BTreeMap;

/// Only one row's decisions need to exist at a time. The flag records whether
/// a source requesting this column includes it on its own axis boundaries.
struct Row<'a> {
    config: Labels,
    required: BTreeMap<&'a str, Demand<'a>>,
}

#[derive(Clone, Copy)]
struct Demand<'a> {
    boundary: bool,
    expected: Option<&'a CellExpectation>,
}

impl<'a> Demand<'a> {
    fn merge(self, into: &mut BTreeMap<&'a str, Self>, key: &'a str) -> Result<(), String> {
        let prior = into.entry(key).or_insert(self);
        if prior.expected != self.expected {
            return Err(format!(
                "Conflicting expectations for '{key}' on the same configuration. Select one matrix or align their expectations."
            ));
        }
        prior.boundary |= self.boundary;
        Ok(())
    }
}

struct Source<'a> {
    product: Option<&'a MatrixProduct>,
    required: Vec<&'a str>,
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
            product: matrix.product.as_ref(),
            required: matrix
                .product
                .as_ref()
                .map(|p| {
                    matrix
                        .columns
                        .iter()
                        .filter(|key| p.column_intent(key) == ProductIntent::Required)
                        .map(String::as_str)
                        .collect()
                })
                .unwrap_or_default(),
            rows: matrix
                .variants
                .iter()
                .map(|v| (&v.config, &v.cells))
                .collect(),
            edges,
        }
    }

    fn contribute(&self, row: &mut Row<'a>) -> Result<(), String> {
        let boundary = self
            .edges
            .iter()
            .all(|&(key, first, last)| row.config[key] == first || row.config[key] == last);
        if let Some(product) = self.product {
            // Visit default ticks and newly ticked exceptions. A wide matrix
            // that defaults to off need never visit every column for each row.
            let local = product
                .overrides
                .get(&row.config)
                .into_iter()
                .flat_map(|cells| cells.iter())
                .filter(|(key, cell)| {
                    cell.intent == Some(ProductIntent::Required)
                        && product.column_intent(key) != ProductIntent::Required
                })
                .map(|(key, _)| key.as_str());
            for key in self.required.iter().copied().chain(local) {
                let (intent, expected) = product.cell(&row.config, key);
                if intent == ProductIntent::Required {
                    Demand { boundary, expected }.merge(&mut row.required, key)?;
                }
            }
        } else {
            for (column, intent) in self.rows[&row.config] {
                if *intent == CellIntent::Required {
                    Demand {
                        boundary,
                        expected: None,
                    }
                    .merge(&mut row.required, column)?;
                }
            }
        }
        Ok(())
    }
}

struct Rows<'a> {
    index: CoordinateIndex<'a>,
    sources: Vec<Source<'a>>,
    possibly_empty: u64,
}

impl<'a> Rows<'a> {
    fn new(def: &'a Definition, selection: &Selection, narrow: bool) -> Result<Self, String> {
        let mut builder = CoordinateBuilder::new(&def.dimensions)?;
        let mut sources = Vec::new();
        let mut possibly_empty = 0;
        let unfiltered = Filters::new();
        for matrix in &def.matrices {
            // Filter before merging so one sheet cannot supply another's ticks.
            if selection.matrix.is_some_and(|key| key != matrix.key) {
                continue;
            }
            if narrow && !selection.permits_axes(&matrix.dimensions) {
                continue;
            }
            let id = sources.len();
            let source = Source::new(matrix, def, selection.policy);
            if let Some(product) = source.product {
                if source.required.is_empty() && selection.slice.is_none() {
                    // A sparse selection can cover the last row of an arbitrarily
                    // large product. Only numbered slices need the unticked rows.
                    for (config, cells) in &product.overrides {
                        if (!narrow || selection.matches(config))
                            && cells
                                .values()
                                .any(|cell| cell.intent == Some(ProductIntent::Required))
                        {
                            builder.point(id, config)?;
                        }
                    }
                } else {
                    builder.product(
                        id,
                        matrix,
                        &def.exclusions,
                        if narrow { &selection.when } else { &unfiltered },
                    )?;
                    possibly_empty += product.overrides.len() as u64;
                }
            } else {
                for variant in &matrix.variants {
                    if (!narrow || selection.matches(&variant.config))
                        && (selection.slice.is_some()
                            || variant.cells.values().any(|&i| i == CellIntent::Required))
                    {
                        builder.point(id, &variant.config)?;
                    }
                }
            }
            sources.push(source);
        }
        Ok(Self {
            index: builder.finish()?,
            sources,
            possibly_empty,
        })
    }

    fn get(&self, ordinal: u64) -> Result<Row<'a>, String> {
        let (config, sources) = self
            .index
            .get(ordinal)
            .expect("ordinal within requested range");
        let mut row = Row {
            config,
            required: BTreeMap::new(),
        };
        for &i in sources {
            self.sources[i].contribute(&mut row)?;
        }
        Ok(row)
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

    fn resolve(&self, row: &Row<'a>) -> Result<Vec<(&Column<'a>, Demand<'a>)>, String> {
        let mut checks = BTreeMap::new();
        let mut gaps = Vec::new();
        for (&column, &demand) in &row.required {
            if let Some(expected) = demand.expected.filter(|e| !e.behaviors.is_empty()) {
                for key in &expected.behaviors {
                    demand.merge(&mut checks, key)?;
                }
            } else if let Some(key) = column.strip_prefix("behavior:") {
                demand.merge(&mut checks, key)?;
            } else if let Some(key) = column.strip_prefix("action:") {
                if demand.expected.is_some() {
                    gaps.push((&self.actions[key], demand));
                    continue;
                }
                let mut matched = false;
                for rule in self.by_action.get(key).into_iter().flatten() {
                    if rule.expectation != Expectation::NotApplicable
                        && matches(&rule.when, &row.config)
                    {
                        demand.merge(&mut checks, &rule.key)?;
                        matched = true;
                    }
                }
                if !matched {
                    gaps.push((&self.actions[key], demand));
                }
            }
        }
        Ok(checks
            .into_iter()
            .map(|(key, demand)| (&self.behaviors[key], demand))
            .chain(gaps)
            .collect())
    }
}

/// If the complete set of tables exceeded the preview budget, retain every
/// row with a candidate in scope. Keep each included row intact so a case
/// can still require checks outside the direct Campaign selection.
fn candidate_rows<'a>(
    def: &'a Definition,
    selection: &'a Selection,
) -> impl Fn(&Labels, &[(&Column, Demand)]) -> bool {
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
        let oversized = result.range.is_none()
            && candidate.is_none()
            && total.saturating_sub(rows.possibly_empty) > MAX_OBLIGATIONS as u64;
        let mut work = 2_000_000usize;
        for ordinal in ordinals {
            if oversized && ordinal >= 128 {
                result.truncated = true;
                break;
            }
            let row = rows.get(ordinal)?;
            let columns = catalog.resolve(&row)?;
            // Column filters can skip every row. Bound that scan as well
            // as the bytes of admitted rows and never launch a prefix.
            let Some(remaining) = work.checked_sub(1 + row.required.len() + columns.len()) else {
                result.truncated = true;
                break;
            };
            work = remaining;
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
                columns
                    .iter()
                    .map(|&(column, demand)| (column, demand.expected)),
                &mut budget,
            ) {
                break;
            }
            for (cell, (_, demand)) in result.obligations[start..].iter_mut().zip(columns) {
                // A tick is a promise even when a rule is still missing.
                // Keep that gap visible instead of hiding the requirement.
                if cell.disposition == Disposition::NotApplicable
                    || (cell.disposition == Disposition::Unspecified
                        && cell.behavior.is_empty()
                        && demand.expected.is_none())
                {
                    cell.disposition = Disposition::Unspecified;
                    cell.reason = "No applicable expectation for this required cell".into();
                } else if !demand.boundary && cell.disposition == Disposition::Missing {
                    cell.disposition = Disposition::Unselected;
                    cell.reason = "Outside the matrix boundaries".into();
                }
            }
        }
        Ok(result)
    }
}
