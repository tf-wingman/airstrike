//! Direct user actions on one saved UI control. Only the caller can authorize
//! an action. The view describes what was selected, never what to execute.

use airstrike_model::{
    Access, AgentRole, CellIntent, ChatAction, ChatView, Definition, Origin, ProgramKind,
    SpecMatrix, TargetDetail,
};
use airstrike_storage::{Error, Result};

use crate::agents::{author::Outcome, isolated::safe_metadata, sanitize};

pub(super) fn change(
    detail: &TargetDetail,
    view: &ChatView,
    action: ChatAction,
) -> Result<Outcome> {
    let target = &detail.target;
    let minimum = match (view.page.as_str(), view.kind.as_str()) {
        ("cases", "case") | ("agents", "agent") => Access::Operator,
        _ => Access::Owner,
    };
    if target.id != view.target_id || target.access < minimum {
        return Err(Error::Forbidden);
    }
    if target.archived || target.revision != view.revision {
        return Err(Error::Conflict(
            "Reopen the active Target and select the control in its current revision.".into(),
        ));
    }
    if view.dirty || view.run_id.is_some() || view.job_id.is_some() {
        return Err(Error::Invalid(
            "Select a saved control in the working view before requesting a change.".into(),
        ));
    }

    // Staging validates the whole resulting graph and persistence rechecks
    // permissions and the original revision under its existing write lock.
    let mut next = detail.definition.clone();
    let (changed, answer) = if view.page == "matrix" {
        matrix(&mut next, view, action)?
    } else {
        switch(&mut next, view, action)?
    };
    Ok(Outcome {
        answer: sanitize(&answer),
        changes: changed.then_some(next),
        launch: None,
    })
}

fn desired(action: ChatAction, current: bool) -> bool {
    match action {
        ChatAction::Enable => true,
        ChatAction::Disable => false,
        ChatAction::Toggle => !current,
    }
}

fn missing() -> Error {
    Error::Invalid("Select one existing control in the current view.".into())
}

fn selected<'a, T>(
    choices: &'a mut [T],
    key: &str,
    identify: impl Fn(&T) -> &str,
) -> Result<&'a mut T> {
    choices
        .iter_mut()
        .find(|item| identify(item) == key)
        .ok_or_else(missing)
}

fn stale() -> Error {
    Error::Conflict("The control has changed. Review its current state first.".into())
}

// Match the protection given to a manual correction in a form. The cloned
// definition is discarded on a no-op, so provenance is unchanged in that case.
fn manual<T: Copy + Into<Option<Origin>> + From<Origin>>(origin: &mut T) -> Result<()> {
    match (*origin).into() {
        Some(Origin::Approved) => {
            return Err(Error::Invalid(
                "Edit approved entries directly in the Target.".into(),
            ));
        }
        Some(Origin::Inferred) => *origin = Origin::Manual.into(),
        _ => {}
    }
    Ok(())
}

// Chat receipts are also used verbatim as the first line of a revision
// reason. A long or formatted label falls back to a stable identifier.
fn label(text: &str) -> Option<&str> {
    (text.len() <= 64
        && !text.is_empty()
        && text.trim() == text
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '+' | '(' | ')'))
        && sanitize(text) == text)
        .then_some(text)
}

fn column_label<'a>(def: &'a Definition, column: &'a str) -> &'a str {
    let Some((kind, key)) = column.split_once(':') else {
        return column;
    };
    let name = match kind {
        "action" => def.actions.iter().find(|a| a.key == key).map(|a| &a.name),
        "behavior" => def.behaviors.iter().find(|b| b.key == key).map(|b| &b.name),
        _ => None,
    };
    name.and_then(|n| label(n)).unwrap_or(key)
}

fn location(matrix: &SpecMatrix, config: &airstrike_model::Labels, index: u64) -> String {
    let name = label(&matrix.name).unwrap_or(&matrix.key);
    let mut text = name.to_owned();
    let mut masked = false;
    // Never display a truncated configuration that could name several rows.
    for axis in &matrix.dimensions {
        let Some(value) = config.get(axis).and_then(|s| label(s)) else {
            return format!("{name}, row {}", index + 1);
        };
        // Formatting a configuration as plain labels must not bypass the
        // redaction applied to structured fields in the model context.
        if !safe_metadata(&serde_json::json!({(axis):value}).to_string()) {
            masked = true;
            continue;
        }
        if text.len() + value.len() + " · ".len() > 256 {
            return format!("{name}, row {}", index + 1);
        }
        text.push_str(" · ");
        text.push_str(value);
    }
    if masked {
        format!("{text} · saved row {}", index + 1)
    } else {
        text
    }
}

fn matrix(def: &mut Definition, view: &ChatView, action: ChatAction) -> Result<(bool, String)> {
    if view.enabled.is_some() {
        return Err(missing());
    }
    let matrix = def
        .matrices
        .iter()
        .find(|m| m.key == view.key)
        .ok_or_else(missing)?;
    let (index, row) = matrix.saved_row(def, &view.config).ok_or_else(missing)?;
    let columns = match view.kind.as_str() {
        "cell" if matrix.columns.contains(&view.column) => {
            if row.cells.get(&view.column).copied() != view.from {
                return Err(stale());
            }
            std::slice::from_ref(&view.column)
        }
        "row" if view.column.is_empty() && view.from.is_none() => matrix.columns.as_slice(),
        _ => return Err(missing()),
    };
    let applicable: Vec<_> = columns
        .iter()
        .filter(|column| row.cells.get(*column) != Some(&CellIntent::NotApplicable))
        .collect();
    if applicable.is_empty() {
        return Err(Error::Invalid(
            "This selection has no applicable cells.".into(),
        ));
    }

    // A mixed row behaves like its header checkbox. An explicit untick also
    // settles an undecided cell, which has no entry in the sparse map.
    let checked = applicable
        .iter()
        .all(|column| row.cells.get(*column) == Some(&CellIntent::Required));
    let (intent, verb, state) = if desired(action, checked) {
        (CellIntent::Required, "Ticked", "ticked")
    } else {
        (CellIntent::Off, "Unticked", "unticked")
    };
    let edits = applicable
        .into_iter()
        .filter(|key| row.cells.get(*key) != Some(&intent))
        .cloned()
        .collect::<Vec<_>>();
    let changed = edits.len();
    let place = location(matrix, &view.config, index);
    let matrix = selected(&mut def.matrices, &view.key, |m| &m.key)?;
    manual(&mut matrix.origin)?;
    for column in edits {
        if let Some(product) = &mut matrix.product {
            product.set_intent(&view.config, &column, Some(intent));
        } else {
            matrix.variants[index as usize].cells.insert(column, intent);
        }
    }
    let answer = if view.kind == "cell" {
        let column = column_label(def, &view.column);
        if changed == 0 {
            format!("{column} is already {state} in {place}.")
        } else {
            format!("{verb} {column} in {place}.")
        }
    } else if changed == 0 {
        format!("All applicable cells are already {state} in {place}.")
    } else {
        let unit = if changed == 1 { "cell" } else { "cells" };
        format!("{verb} {changed} {unit} in {place}.")
    };
    Ok((changed > 0, answer))
}

fn switch(def: &mut Definition, view: &ChatView, action: ChatAction) -> Result<(bool, String)> {
    if !view.column.is_empty() || !view.config.is_empty() || view.from.is_some() {
        return Err(missing());
    }
    let before = view.enabled.ok_or_else(missing)?;
    let after = desired(action, before);
    let key = &view.key;
    let (flag, expected, value, name) = match (view.page.as_str(), view.kind.as_str()) {
        ("hosts", "host") => {
            let host = selected(&mut def.hosts, key, |h| &h.key)?;
            manual(&mut host.origin)?;
            (&mut host.disabled, !before, !after, &host.name)
        }
        ("hosts", "resource") => {
            let item = selected(&mut def.resources, key, |r| &r.key)?;
            manual(&mut item.origin)?;
            (&mut item.disabled, !before, !after, &item.name)
        }
        ("cases", "case") => {
            let case = selected(&mut def.cases, key, |c| &c.key)?;
            manual(&mut case.origin)?;
            (&mut case.disabled, !before, !after, &case.name)
        }
        ("campaigns", "campaign") => {
            let campaign = selected(&mut def.campaigns, key, |c| &c.key)?;
            manual(&mut campaign.origin)?;
            (&mut campaign.retired, !before, !after, &campaign.name)
        }
        ("agents", "agent") => {
            let agent = selected(&mut def.agents, key, |a| &a.key)?;
            if agent.role == AgentRole::Coordinator {
                return Err(Error::Invalid(
                    "Manage Coordinators directly in Agents.".into(),
                ));
            }
            (&mut agent.disabled, !before, !after, &agent.name)
        }
        ("programs", "program") => {
            let program = selected(&mut def.programs, key, |p| &p.key)?;
            if program.kind == ProgramKind::Recovery || program.parent.is_empty() {
                return Err(Error::Invalid(
                    "Select a non-recovery Target Program clone.".into(),
                ));
            }
            manual(&mut program.origin)?;
            (&mut program.active, before, after, &program.name)
        }
        _ => return Err(missing()),
    };
    if *flag != expected {
        return Err(stale());
    }
    *flag = value;
    let state = match (view.kind.as_str(), after) {
        ("campaign", false) => "retired",
        ("program" | "campaign", true) => "active",
        ("program", false) => "inactive",
        ("agent", false) => "suspended",
        (_, true) => "enabled",
        (_, false) => "disabled",
    };
    let status = if before == after { "already" } else { "now" };
    let name = label(name).unwrap_or(key);
    Ok((
        before != after,
        format!(
            "The {} {name} is {status} {state}.",
            super::view::item_name(&view.kind)
        ),
    ))
}

#[cfg(test)]
mod tests;
