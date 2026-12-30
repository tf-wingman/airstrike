use crate::{Light, light, model::*};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

/// A single Configuration and Operation. Counts are by selected obligation, so
/// extra trials and overlapping Test Cases never inflate the denominator.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct MatrixCell {
    pub config: Labels,
    pub action: String,
    pub behaviors: Vec<String>,
    pub obligations: Vec<String>,
    pub checks: Vec<String>,
    pub cases: Vec<String>,
    pub jobs: Vec<Uuid>,
    pub dispositions: BTreeMap<Disposition, u32>,
    pub counts: Counts,
    /// Passing obligations whose frozen expectation requires refusal.
    pub verified_refusals: u32,
    pub missing_results: u32,
    pub light: Light,
    pub active: bool,
    /// At least one current Assertion in this selected group has a provisional
    /// Judge decision. Show this separately from the verdict light.
    pub provisional: bool,
    /// User-facing summaries. The original messages remain in the frozen plan and assessment.
    pub reasons: Vec<String>,
}

impl MatrixCell {
    pub fn row_label(&self) -> String {
        if self.config.is_empty() {
            return "Default".into();
        }
        self.config
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn status_label(&self) -> &'static str {
        let selected = self
            .dispositions
            .get(&Disposition::Selected)
            .copied()
            .unwrap_or_default();
        match self.light {
            Light::Dash => match self.dispositions.keys().next() {
                _ if self.dispositions.contains_key(&Disposition::Missing) => "Missing test case",
                _ if self.dispositions.contains_key(&Disposition::Unspecified) => "Unspecified",
                _ if selected > 0 => "Mapped",
                _ if self.dispositions.len() != 1 => "No selection",
                Some(Disposition::Invalid) => "Invalid",
                Some(Disposition::Excluded) => "Excluded",
                Some(Disposition::NotApplicable) => "Not applicable",
                Some(Disposition::Unselected) => "Unselected",
                _ => "No selection",
            },
            Light::Green if self.verified_refusals > 0 => "Pass · Verified refusal",
            Light::Yellow if self.missing_results == selected => "Result unavailable",
            Light::Yellow if self.counts.blocked == selected => "Blocked",
            Light::Yellow if self.counts.error == selected => "Error",
            Light::Yellow if self.counts.inconclusive == selected => "Inconclusive",
            Light::Yellow => "Partial",
            light => light.label(),
        }
    }

    fn observe(&mut self, result: &Cell) {
        self.active |= result.active || result.verdict == Verdict::Running;
        let count = match result.verdict {
            Verdict::Pass => &mut self.counts.pass,
            Verdict::Fail => &mut self.counts.fail,
            Verdict::NotRun => &mut self.counts.not_run,
            Verdict::Running => &mut self.counts.running,
            Verdict::Blocked => &mut self.counts.blocked,
            Verdict::Error => &mut self.counts.error,
            Verdict::Inconclusive => &mut self.counts.inconclusive,
        };
        *count += 1;
    }

    fn finish(mut self) -> Self {
        for fields in [
            &mut self.behaviors,
            &mut self.checks,
            &mut self.cases,
            &mut self.reasons,
        ] {
            fields.sort_unstable();
            fields.dedup();
        }
        self.jobs.sort_unstable();
        self.jobs.dedup();
        self.light = light(&self.counts, self.active);
        if self.missing_results > 0 && !matches!(self.light, Light::Red | Light::Blue) {
            self.light = Light::Yellow;
        }
        self
    }
}

/// Show proposed mappings and coverage gaps without implying execution.
pub fn preview_cells(plan: &Plan) -> Vec<MatrixCell> {
    project(plan, None, |fact| Some((&fact.config, &fact.action)))
        .into_values()
        .collect()
}

/// Use the frozen plan and its recorded assessment exclusively.
pub fn matrix_cells(run: &Run) -> Vec<MatrixCell> {
    project(&run.plan, Some(run), |fact| {
        Some((&fact.config, &fact.action))
    })
    .into_values()
    .collect()
}

/// A sparse index into one named matrix in a specific plan revision.
/// Undecided, unticked and inapplicable cells carry no result even if
/// another matrix requested the same Expected Behavior for the same Configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpecGrid(BTreeMap<(usize, usize), MatrixCell>);

impl SpecGrid {
    pub fn preview(plan: &Plan, matrix_key: &str) -> Self {
        Self::build(plan, None, matrix_key)
    }

    pub fn execution(run: &Run, matrix_key: &str) -> Self {
        Self::build(&run.plan, Some(run), matrix_key)
    }

    /// Use indices from the plan's declared Configuration and column order.
    pub fn get(&self, row: usize, column: usize) -> Option<&MatrixCell> {
        self.0.get(&(row, column))
    }

    /// Visit only the cells represented in the plan, in declared order.
    pub fn iter(&self) -> impl Iterator<Item = ((usize, usize), &MatrixCell)> {
        self.0.iter().map(|(&location, cell)| (location, cell))
    }

    fn build(plan: &Plan, run: Option<&Run>, key: &str) -> Self {
        if plan.scope.matrix.as_deref().is_some_and(|name| name != key) {
            return Self::default();
        }
        let Some(matrix) = plan.definition.matrices.iter().find(|m| m.key == key) else {
            return Self::default();
        };
        let coordinates = matrix
            .product
            .as_ref()
            .and_then(|_| matrix.product_index(&plan.definition, &Filters::new()).ok());
        let rows: HashMap<_, _> = matrix
            .variants
            .iter()
            .enumerate()
            .map(|(i, row)| (&row.config, i))
            .collect();
        let mut actions = HashMap::new();
        let mut behaviors = HashMap::new();
        for (i, column) in matrix.columns.iter().enumerate() {
            match column.split_once(':') {
                Some(("action", key)) => actions.insert(key, i),
                Some(("behavior", key)) => behaviors.insert(key, i),
                _ => continue,
            };
        }
        let rules: HashMap<_, _> = plan
            .definition
            .behaviors
            .iter()
            .map(|b| (b.key.as_str(), b))
            .collect();
        Self(project(plan, run, |fact| {
            let row = match &coordinates {
                Some(index) => usize::try_from(index.position(&fact.config)?).ok()?,
                None => *rows.get(&fact.config)?,
            };
            let direct = behaviors.get(fact.behavior.as_str());
            let column = *direct.or_else(|| actions.get(fact.action.as_str()))?;
            let key = &matrix.columns[column];
            let (intent, expected) = match &matrix.product {
                Some(product) => product.cell(&fact.config, key),
                None => (matrix.variants[row].cells.get(key).copied().into(), None),
            };
            if intent != ProductIntent::Required {
                return None;
            }
            if direct.is_some() {
                return Some((row, column));
            }
            if let Some(expected) = expected {
                // Prose alone creates a gap with no assertion key. An explicit
                // mapping can also request a rule outside its conditions.
                if expected.behaviors.is_empty() {
                    return fact.behavior.is_empty().then_some((row, column));
                }
                expected
                    .behaviors
                    .contains(&fact.behavior)
                    .then_some((row, column))
            } else {
                // A different matrix can explicitly require an Expected Behavior
                // outside its conditions, creating a gap only there.
                if let Some(rule) = rules.get(fact.behavior.as_str())
                    && (rule.expectation == Expectation::NotApplicable
                        || !rule.when.iter().all(|(key, choices)| {
                            fact.config.get(key).is_some_and(|v| choices.contains(v))
                        }))
                {
                    return None;
                }
                Some((row, column))
            }
        }))
    }
}

pub fn column_label(def: &Definition, column: &str) -> String {
    let Some((kind, key)) = column.split_once(':') else {
        return column.to_owned();
    };
    let name = match kind {
        "action" => def
            .actions
            .iter()
            .find(|item| item.key == key)
            .map(|item| item.name.as_str()),
        "behavior" => def
            .behaviors
            .iter()
            .find(|item| item.key == key)
            .map(|item| item.name.as_str()),
        _ => None,
    };
    name.filter(|s| !s.is_empty()).unwrap_or(key).to_owned()
}

pub fn intent_symbol(intent: Option<CellIntent>) -> &'static str {
    match intent {
        Some(CellIntent::Required) => "☑",
        Some(CellIntent::Off) => "☐",
        Some(CellIntent::NotApplicable) => "—",
        None => "?",
    }
}

pub fn intent_label(intent: Option<CellIntent>) -> &'static str {
    match intent {
        Some(CellIntent::Required) => "Required",
        Some(CellIntent::Off) => "Unticked",
        Some(CellIntent::NotApplicable) => "Not applicable",
        None => "Undecided",
    }
}

fn project<'a, K: Ord>(
    plan: &'a Plan,
    run: Option<&Run>,
    key: impl Fn(&'a Obligation) -> Option<K>,
) -> BTreeMap<K, MatrixCell> {
    let refusals: HashSet<_> = plan
        .definition
        .behaviors
        .iter()
        .filter(|b| b.expectation == Expectation::Refuse)
        .map(|b| b.key.as_str())
        .collect();
    let provisional: HashSet<_> = run
        .into_iter()
        .flat_map(|run| &run.assessment.checks)
        .filter(|check| check.provisional)
        .map(|check| (&check.assignment_key, &check.key))
        .collect();
    let mut assignments = HashMap::<&str, Vec<(&Assignment, &PlannedCheck)>>::new();
    let mut jobs = HashMap::<&str, Vec<Uuid>>::new();
    let mut results = HashMap::new();
    for assignment in &plan.assignments {
        for check in &assignment.checks {
            assignments
                .entry(&check.obligation)
                .or_default()
                .push((assignment, check));
        }
    }
    if let Some(run) = run {
        for job in &run.jobs {
            jobs.entry(&job.assignment_key).or_default().push(job.id);
        }
        for result in &run.assessment.cells {
            results.insert(result.obligation.as_str(), result);
        }
    }
    let mut cells = BTreeMap::new();
    for fact in &plan.obligations {
        let Some(key) = key(fact) else { continue };
        let cell = cells.entry(key).or_insert_with(|| MatrixCell {
            config: fact.config.clone(),
            action: fact.action.clone(),
            ..Default::default()
        });
        let subject = if fact.behavior.is_empty() {
            &fact.action
        } else {
            cell.behaviors.push(fact.behavior.clone());
            &fact.behavior
        };
        cell.obligations.push(fact.key.clone());
        *cell.dispositions.entry(fact.disposition).or_default() += 1;
        if !fact.reason.is_empty() {
            cell.reasons
                .push(format!("{subject} · {}", fact.display_reason()));
        }
        if fact.disposition != Disposition::Selected {
            continue;
        }
        cell.checks.extend(fact.checks.iter().cloned());
        for (assignment, check) in assignments.get(fact.key.as_str()).into_iter().flatten() {
            cell.provisional |= provisional.contains(&(&assignment.key, &check.key));
            if !check.key.is_empty() {
                cell.checks.push(check.key.clone());
            }
            cell.cases.push(assignment.case.clone());
            if let Some(ids) = jobs.get(assignment.key.as_str()) {
                cell.jobs.extend_from_slice(ids);
            }
            if !assignment.blocked.is_empty() {
                cell.reasons
                    .push(format!("{} · {}", assignment.case, assignment.blocked));
            }
        }
        if let Some(result) = results.get(fact.key.as_str()) {
            cell.observe(result);
            if result.verdict == Verdict::Pass && refusals.contains(fact.behavior.as_str()) {
                cell.verified_refusals += 1;
            }
            if !result.reason.is_empty() {
                cell.reasons
                    .push(format!("{subject} · {}", result.display_reason()));
            }
        } else if run.is_some() {
            cell.missing_results += 1;
            cell.reasons.push(format!("{subject} · Result unavailable"));
        }
    }
    cells
        .into_iter()
        .map(|(key, cell)| (key, cell.finish()))
        .collect()
}
