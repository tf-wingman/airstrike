//! Resolve UI references against one frozen plan. A key on the current
//! Target may already describe an entirely different case or matrix.

use super::excerpt;
use crate::agents::isolated::safe_metadata;
use airstrike_model::{CellIntent, ChatView, CheckResult, Expectation, Labels, Obligation, Run};
use airstrike_storage::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashSet;

#[cfg(test)]
mod tests;

pub(super) struct Focus<'a> {
    pub summary: Value,
    pub checks: Vec<&'a CheckResult>,
}

// Job and result keys are opaque. Include the saved variant so a later
// change to the Target's dimensions cannot relabel historical evidence.
fn variant(config: &Labels) -> Value {
    let mut sample = json!({});
    for (key, value) in config.iter().take(16) {
        if key.len() + value.len() <= 256 && safe_metadata(&json!({(key): value}).to_string()) {
            sample[key] = json!(value);
        }
    }
    json!({"total_dimensions":config.len(), "config_sample":sample})
}

pub(super) fn select<'a>(run: &'a Run, view: &ChatView) -> Result<Option<Focus<'a>>> {
    // An explicit run in the user's question can override the pinned run.
    if view.run_id != Some(run.id) {
        return Ok(None);
    }
    if view.target_id != run.target_id || run.plan.target_id != run.target_id {
        return Err(Error::Forbidden);
    }
    let mut summary = json!({"kind":view.kind, "run_id":run.id});
    let selected_assignment = if let Some(id) = view.job_id {
        let job = run
            .jobs
            .iter()
            .find(|j| j.id == id)
            .ok_or(Error::NotFound)?;
        let assignment = run
            .plan
            .assignments
            .iter()
            .find(|a| a.key == job.assignment_key)
            .ok_or(Error::NotFound)?;
        if view.kind == "case" && assignment.case != view.key {
            return Err(Error::NotFound);
        }
        summary["job"] = json!({
            "id":id,"status":job.status,"host":job.host,"build_host":job.build_host,
            "variant":variant(&assignment.config),
            "case":assignment.case,"assignment":assignment.key,
            "trials":job.trials.len(),"held":job.held,"quarantined":job.quarantined,
            "reason":excerpt(&job.reason)
        });
        Some(assignment)
    } else if view.kind == "job" {
        return Err(Error::NotFound);
    } else {
        None
    };
    let selected = match view.kind.as_str() {
        "result" => {
            let item = run
                .plan
                .obligations
                .iter()
                .find(|o| o.key == view.key)
                .ok_or(Error::NotFound)?;
            summary["variant"] = variant(&item.config);
            Some(vec![item])
        }
        "cell" | "row" => Some(requirements(run, view, &mut summary)?),
        _ => None,
    };
    let mut keys = HashSet::new();
    if let Some(items) = selected {
        summary["total_obligations"] = json!(items.len());
        let mut sample = Vec::new();
        for item in items {
            keys.extend(&item.checks);
            if sample.len() >= 8 {
                continue;
            }
            let cell = run
                .assessment
                .cells
                .iter()
                .find(|c| c.obligation == item.key);
            sample.push(json!({
                "key":item.key,"action":item.action,"behavior":item.behavior,
                "disposition":item.disposition,"reason":excerpt(item.display_reason()),
                "verdict":cell.map(|c| c.verdict),"counts":cell.map(|c| &c.counts),
                "assessment":cell.map(|c| excerpt(c.display_reason()))
            }));
        }
        summary["obligation_sample"] = json!(sample);
    } else if view.kind == "case" {
        if !run.plan.definition.cases.iter().any(|c| c.key == view.key) {
            return Err(Error::NotFound);
        }
        for assignment in run.plan.assignments.iter().filter(|a| a.case == view.key) {
            keys.extend(assignment.checks.iter().map(|c| &c.key));
        }
        summary["case"] = json!(view.key);
    } else if let Some(assignment) = selected_assignment {
        keys.extend(assignment.checks.iter().map(|c| &c.key));
    } else {
        return Ok(None);
    }
    let checks: Vec<_> = run
        .assessment
        .checks
        .iter()
        .filter(|c| {
            keys.contains(&c.key)
                && selected_assignment.is_none_or(|assignment| c.assignment_key == assignment.key)
        })
        .collect();
    summary["total_checks"] = json!(checks.len());
    summary["check_counts"] =
        json!(airstrike_core::evaluator::decide(checks.iter().map(|c| c.verdict), 0).1);
    Ok(Some(Focus { summary, checks }))
}

/// An unticked cell must never inherit a check from another matrix that
/// happens to require the same promise for the same configuration.
fn requirements<'a>(
    run: &'a Run,
    view: &ChatView,
    summary: &mut Value,
) -> Result<Vec<&'a Obligation>> {
    let definition = &run.plan.definition;
    let matrix = definition
        .matrices
        .iter()
        .find(|m| m.key == view.key)
        .ok_or(Error::NotFound)?;
    let (_, row) = matrix
        .saved_row(definition, &view.config)
        .ok_or(Error::NotFound)?;
    summary["matrix"] = json!(matrix.key);
    let columns = if view.kind == "cell" {
        if !matrix.columns.contains(&view.column) {
            return Err(Error::NotFound);
        }
        summary["column"] = json!(view.column);
        summary["frozen_intent"] = json!(row.cells.get(&view.column));
        std::slice::from_ref(&view.column)
    } else {
        matrix.columns.as_slice()
    };
    if run
        .plan
        .scope
        .matrix
        .as_ref()
        .is_some_and(|key| key != &matrix.key)
    {
        return Ok(Vec::new());
    }
    let mut actions = HashSet::new();
    let mut gaps = HashSet::new();
    let mut behaviors = HashSet::new();
    for column in columns {
        if row.cells.get(column) != Some(&CellIntent::Required) {
            continue;
        }
        if let Some(expected) = matrix
            .product
            .as_ref()
            .and_then(|p| p.cell(&row.config, column).1)
        {
            if !expected.behaviors.is_empty() {
                behaviors.extend(expected.behaviors.iter().map(String::as_str));
                continue;
            }
            if let Some(key) = column.strip_prefix("action:") {
                gaps.insert(key);
                continue;
            }
        }
        if let Some(key) = column.strip_prefix("action:") {
            actions.insert(key);
        } else if let Some(key) = column.strip_prefix("behavior:") {
            behaviors.insert(key);
        }
    }
    // Mirror the planner's grouped-action applicability without replanning.
    for rule in &definition.behaviors {
        if actions.contains(rule.action.as_str())
            && rule.expectation != Expectation::NotApplicable
            && rule
                .when
                .iter()
                .all(|(key, values)| row.config.get(key).is_some_and(|v| values.contains(v)))
        {
            behaviors.insert(rule.key.as_str());
        }
    }
    Ok(run
        .plan
        .obligations
        .iter()
        .filter(|o| {
            o.config == row.config
                && (behaviors.contains(o.behavior.as_str())
                    || o.behavior.is_empty()
                        && (actions.contains(o.action.as_str())
                            || gaps.contains(o.action.as_str())))
        })
        .collect())
}
