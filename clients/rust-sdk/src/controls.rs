//! Local previews for direct chat controls. The server rechecks the selection,
//! revision, permissions and resulting definition before saving any change.

use crate::model::{
    Access, AgentRole, CellIntent, ChatAction, ChatView, Definition, Origin, ProgramKind,
    TargetDetail,
};

const MISSING: &str = "Select one existing control in the current view.";
const STALE: &str = "This selection changed. Select it again in the current revision.";

/// Describe the change next to the exact selection shown in a chat composer.
/// First match the entire user request with [ChatAction::for_view]. Keep the
/// same selection and action when sending the approved request.
pub fn control_preview(
    detail: &TargetDetail,
    agent: &str,
    view: &ChatView,
    action: ChatAction,
) -> Result<String, &'static str> {
    let target = &detail.target;
    if target.id != view.target_id || target.revision != view.revision {
        return Err(STALE);
    }
    if target.archived || target.access < Access::Operator {
        return Err("Changes require operator access on an active Target.");
    }
    if view.dirty {
        return Err("Save or discard unsaved changes and select the control again.");
    }
    if view.run_id.is_some() || view.job_id.is_some() {
        return Err("Run evidence is read-only. Select a control in the working view.");
    }
    let def = &detail.definition;
    if !def
        .agents
        .iter()
        .any(|a| a.key == agent && a.role == AgentRole::Coordinator && !a.disabled)
    {
        return Err("Select an enabled Coordinator to change a control.");
    }
    if target.access < Access::Owner
        && !matches!(
            (view.page.as_str(), view.kind.as_str()),
            ("cases", "case") | ("agents", "agent")
        )
    {
        return Err("Only a Target owner can change this control in chat.");
    }
    if view.key.is_empty() {
        return Err(MISSING);
    }
    if view.page == "matrix" {
        matrix_preview(def, view, action)
    } else {
        switch_preview(def, view, action)
    }
}

fn desired(action: ChatAction, current: bool) -> bool {
    match action {
        ChatAction::Enable => true,
        ChatAction::Disable => false,
        ChatAction::Toggle => !current,
    }
}

fn selected<'a, T>(
    choices: &'a [T],
    key: &str,
    identify: impl Fn(&T) -> &str,
) -> Result<&'a T, &'static str> {
    choices
        .iter()
        .find(|item| identify(item) == key)
        .ok_or(MISSING)
}

fn effect(
    origin: Option<Origin>,
    change: Option<String>,
    prior: &str,
) -> Result<String, &'static str> {
    if origin == Some(Origin::Approved) {
        return Err("Edit approved entries directly in the Target.");
    }
    let Some(change) = change else {
        return Ok(format!("No change. {prior}"));
    };
    let mut text = format!("{change} {prior}");
    if origin == Some(Origin::Inferred) {
        text.push_str(" This marks the inferred entry as manual.");
    }
    Ok(text)
}

fn matrix_preview(
    def: &Definition,
    view: &ChatView,
    action: ChatAction,
) -> Result<String, &'static str> {
    use CellIntent::*;
    if view.enabled.is_some() {
        return Err(MISSING);
    }
    let matrix = selected(&def.matrices, &view.key, |m| &m.key)?;
    let row = matrix
        .variants
        .iter()
        .find(|r| r.config == view.config)
        .ok_or(MISSING)?;
    let columns = match view.kind.as_str() {
        "cell" if matrix.columns.contains(&view.column) => {
            if row.cells.get(&view.column).copied() != view.from {
                return Err(STALE);
            }
            std::slice::from_ref(&view.column)
        }
        "row" if view.column.is_empty() && view.from.is_none() => matrix.columns.as_slice(),
        _ => return Err(MISSING),
    };
    let (mut ticked, mut off, mut undecided, mut skipped) = (0, 0, 0, 0);
    for column in columns {
        match row.cells.get(column) {
            Some(Required) => ticked += 1,
            Some(Off) => off += 1,
            Some(NotApplicable) => skipped += 1,
            None => undecided += 1,
        }
    }
    let applicable = ticked + off + undecided;
    if applicable == 0 {
        return Err("This selection has no applicable cells.");
    }
    // A mixed row toggles on. Unticking explicitly settles undecided cells.
    let (verb, changed) = if desired(action, ticked == applicable) {
        ("Tick", off + undecided)
    } else {
        ("Untick", ticked + undecided)
    };
    let (change, prior) = if view.kind == "cell" {
        let prior = if ticked > 0 {
            "ticked"
        } else if off > 0 {
            "unticked"
        } else {
            "undecided"
        };
        (format!("{verb} this cell."), format!("Currently {prior}."))
    } else {
        let noun = if changed == 1 { "cell" } else { "cells" };
        (
            format!("{verb} {changed} {noun} in this row."),
            format!("{ticked} ticked, {off} unticked, {undecided} undecided, {skipped} skipped."),
        )
    };
    effect(matrix.origin, (changed > 0).then_some(change), &prior)
}

fn switch_preview(
    def: &Definition,
    view: &ChatView,
    action: ChatAction,
) -> Result<String, &'static str> {
    if !view.column.is_empty() || !view.config.is_empty() || view.from.is_some() {
        return Err(MISSING);
    }
    let (before, origin) = match (view.page.as_str(), view.kind.as_str()) {
        ("hosts", "host") => {
            let h = selected(&def.hosts, &view.key, |h| &h.key)?;
            (!h.disabled, h.origin)
        }
        ("hosts", "resource") => {
            let r = selected(&def.resources, &view.key, |r| &r.key)?;
            (!r.disabled, r.origin)
        }
        ("cases", "case") => {
            let c = selected(&def.cases, &view.key, |c| &c.key)?;
            (!c.disabled, Some(c.origin))
        }
        ("campaigns", "campaign") => {
            let c = selected(&def.campaigns, &view.key, |c| &c.key)?;
            (!c.retired, c.origin)
        }
        ("agents", "agent") => {
            let a = selected(&def.agents, &view.key, |a| &a.key)?;
            if a.role == AgentRole::Coordinator {
                return Err("Manage Coordinators directly in Agents.");
            }
            (!a.disabled, None)
        }
        ("programs", "program") => {
            let p = selected(&def.programs, &view.key, |p| &p.key)?;
            if p.kind == ProgramKind::Recovery || p.parent.is_empty() {
                return Err("Select a non-recovery Target Program clone.");
            }
            (p.active, p.origin)
        }
        _ => return Err(MISSING),
    };
    if view.enabled != Some(before) {
        return Err(STALE);
    }
    let (on, off, active, inactive) = match view.kind.as_str() {
        "agent" => ("Resume", "Suspend", "enabled", "suspended"),
        "campaign" => ("Restore", "Retire", "active", "retired"),
        "program" => ("Activate", "Deactivate", "active", "inactive"),
        _ => ("Enable", "Disable", "enabled", "disabled"),
    };
    let prior = if before { active } else { inactive };
    let after = desired(action, before);
    let verb = if after { on } else { off };
    let subject = match view.kind.as_str() {
        "case" => "test case",
        kind => kind,
    };
    effect(
        origin,
        (before != after).then(|| format!("{verb} this {subject}.")),
        &format!("Currently {prior}."),
    )
}
