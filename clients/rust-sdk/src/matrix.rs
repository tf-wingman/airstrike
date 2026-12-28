use crate::{Light, light, model::*};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

/// A single configuration and Action. Counts are by selected obligation, so
/// extra trials and duplicate case coverage never inflate the denominator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixCell {
    pub config: Labels,
    pub action: String,
    pub behaviors: Vec<String>,
    pub obligations: Vec<String>,
    pub cases: Vec<String>,
    pub jobs: Vec<Uuid>,
    pub dispositions: BTreeMap<Disposition, u32>,
    pub counts: Counts,
    pub missing_results: u32,
    pub light: Light,
    pub active: bool,
    /// At least one current check in this selected group has a provisional
    /// Judge decision. Show this separately from the verdict light.
    pub provisional: bool,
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
                _ if self.dispositions.contains_key(&Disposition::Missing) => "Missing case",
                _ if self.dispositions.contains_key(&Disposition::Unspecified) => "Unspecified",
                _ if selected > 0 => "Mapped",
                _ if self.dispositions.len() != 1 => "No selection",
                Some(Disposition::Invalid) => "Invalid",
                Some(Disposition::Excluded) => "Excluded",
                Some(Disposition::NotApplicable) => "Not applicable",
                Some(Disposition::Unselected) => "Unselected",
                _ => "No selection",
            },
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
        for fields in [&mut self.behaviors, &mut self.cases, &mut self.reasons] {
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
    project(plan, None)
}

/// Use the frozen plan and its recorded assessment exclusively.
pub fn matrix_cells(run: &Run) -> Vec<MatrixCell> {
    project(&run.plan, Some(run))
}

fn project(plan: &Plan, run: Option<&Run>) -> Vec<MatrixCell> {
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
        let cell = cells
            .entry((&fact.config, &fact.action))
            .or_insert_with(|| MatrixCell {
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
            cell.reasons.push(format!("{subject} · {}", fact.reason));
        }
        if fact.disposition != Disposition::Selected {
            continue;
        }
        for (assignment, check) in assignments.get(fact.key.as_str()).into_iter().flatten() {
            cell.provisional |= provisional.contains(&(&assignment.key, &check.key));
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
            if !result.reason.is_empty() {
                cell.reasons.push(format!("{subject} · {}", result.reason));
            }
        } else if run.is_some() {
            cell.missing_results += 1;
            cell.reasons.push(format!("{subject} · Result unavailable"));
        }
    }
    cells.into_values().map(MatrixCell::finish).collect()
}
