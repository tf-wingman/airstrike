//! Validate and scope proposed changes to a Target's working definition.

mod cells;
mod merge;
mod prompt;
mod refinement;
mod scope;

use super::{Mode, object::Object};
use airstrike_core::programs::catalog;
use airstrike_model::{AgentRole, Definition, LaunchScope, Origin, ProgramKind, Task};
use merge::merge;
use scope::Scope;
use serde::Deserialize;

pub(super) use prompt::instructions;

pub(super) struct Outcome {
    pub answer: String,
    pub changes: Option<Definition>,
    pub launch: Option<LaunchScope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    answer: String,
    #[serde(default)]
    changes: Object<Definition>,
    #[serde(default)]
    remove: Object<Removals>,
    #[serde(default)]
    cell_edits: Vec<airstrike_model::MatrixCellEdit>,
    launch: Option<Object<LaunchScope>>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Removals {
    hosts: Vec<String>,
    resources: Vec<String>,
    dimensions: Vec<String>,
    matrices: Vec<String>,
    actions: Vec<String>,
    behaviors: Vec<String>,
    cases: Vec<String>,
    campaigns: Vec<String>,
    programs: Vec<String>,
}

/// This is a proposal against one snapshot. The controller must separately
/// verify caller grants, validate the complete graph and compare revisions.
pub(super) fn parse(
    role: AgentRole,
    mode: Mode,
    reply: &str,
    current: &Definition,
) -> Result<Outcome, String> {
    if reply.trim().is_empty() || reply.contains('\0') {
        return Err("The Agent returned an empty or invalid answer.".into());
    }
    if matches!(mode, Mode::Chat | Mode::Review) {
        return Ok(Outcome {
            answer: reply.trim().into(),
            changes: None,
            launch: None,
        });
    }
    let scope =
        Scope::for_request(role, mode).ok_or("This role cannot author the requested change.")?;
    let Object(Proposal {
        answer,
        changes: Object(mut changes),
        remove: Object(remove),
        cell_edits,
        launch,
    }) = airstrike_model::strict_json(reply)
        .and_then(serde_json::from_value)
        .map_err(|_| "The Agent returned an invalid proposal. No changes were made.")?;
    if answer.trim().is_empty() || answer.contains('\0') {
        return Err("A proposal needs an explanation.".into());
    }
    if launch.is_some() && !scope.launch {
        return Err("Only a Coordinator with a launch request can start a run.".into());
    }
    if mode == Mode::Iterate
        && launch.as_ref().is_some_and(|Object(selection)| {
            selection.cases.is_empty() && selection.campaign.trim().is_empty()
        })
    {
        return Err("Iteration requires an explicit test case or campaign.".into());
    }
    scope.check(&changes)?;
    if !cell_edits.is_empty() {
        if role != AgentRole::Coordinator || mode != Mode::Edit {
            return Err("Tick or untick cells through an explicit Coordinator /edit.".into());
        }
        if !changes.matrices.is_empty() || !remove.matrices.is_empty() {
            return Err("Edit cells separately from changes to the matrix structure.".into());
        }
    }
    if !(scope.delete && scope.matrix)
        && (!remove.dimensions.is_empty()
            || !remove.matrices.is_empty()
            || !remove.actions.is_empty()
            || !remove.behaviors.is_empty())
        || !(scope.delete && scope.cases)
            && (!remove.cases.is_empty() || !remove.campaigns.is_empty())
        || !(scope.delete && scope.inventory)
            && (!remove.hosts.is_empty() || !remove.resources.is_empty())
        || !(scope.delete && scope.programs) && !remove.programs.is_empty()
    {
        return Err("The proposed removals exceed this Agent's role or request.".into());
    }
    // The first named matrix takes over from implicit configuration coverage.
    // Discovery and launch requests must never silently narrow existing work.
    if !changes.matrices.is_empty()
        && !current.actions.is_empty()
        && (scope.launch || (current.matrices.is_empty() && !scope.delete))
    {
        return Err("Use /edit to change existing coverage with a Spec Matrix.".into());
    }
    validate_changes(&mut changes, current)?;
    cells::preserve(&current.matrices, &changes.matrices)?;
    if mode.launches() {
        refinement::preserve_checks(current, &changes)?;
    }

    // Never infer authorship from a key. The save path also requires the
    // caller to remain an owner for corrections to existing planning records.
    let mut next = Definition {
        actions: merge(
            &current.actions,
            changes.actions,
            &remove.actions,
            |v| &v.key,
            |v| scope.editable(v.origin),
        )?,
        behaviors: merge(
            &current.behaviors,
            changes.behaviors,
            &remove.behaviors,
            |v| &v.key,
            |v| scope.editable(v.origin),
        )?,
        cases: merge(
            &current.cases,
            changes.cases,
            &remove.cases,
            |v| &v.key,
            |v| scope.editable(v.origin),
        )?,
        dimensions: merge(
            &current.dimensions,
            changes.dimensions,
            &remove.dimensions,
            |v| &v.key,
            |v| scope.editable_draft(v.origin),
        )?,
        matrices: merge(
            &current.matrices,
            changes.matrices,
            &remove.matrices,
            |v| &v.key,
            |v| scope.editable_draft(v.origin),
        )?,
        campaigns: merge(
            &current.campaigns,
            changes.campaigns,
            &remove.campaigns,
            |v| &v.key,
            |v| scope.editable_draft(v.origin) && !v.retired,
        )?,
        hosts: merge(
            &current.hosts,
            changes.hosts,
            &remove.hosts,
            |v| &v.key,
            |v| scope.editable_draft(v.origin) && v.binding.is_empty(),
        )?,
        resources: merge(
            &current.resources,
            changes.resources,
            &remove.resources,
            |v| &v.key,
            |v| scope.editable_draft(v.origin) && v.disabled,
        )?,
        programs: merge(
            &current.programs,
            changes.programs,
            &remove.programs,
            |v| &v.key,
            |v| scope.editable_draft(v.origin) && !v.active,
        )?,
        agents: current.agents.clone(),
        exclusions: current.exclusions.clone(),
    };
    cells::apply(&mut next, &cell_edits)?;
    if !current.matrices.is_empty() && next.matrices.is_empty() && !next.actions.is_empty() {
        return Err(
            "Removing the last Spec Matrix would enable implicit coverage. Edit the Target directly."
                .into(),
        );
    }
    if mode == Mode::Iterate && launch.is_none() && &next != current {
        return Err("An iteration cannot save changes without a scoped run.".into());
    }
    Ok(Outcome {
        answer: answer.trim().into(),
        changes: (&next != current).then_some(next),
        launch: launch.map(|Object(selector)| selector),
    })
}

fn validate_changes(changes: &mut Definition, current: &Definition) -> Result<(), String> {
    if changes
        .cases
        .iter()
        .flat_map(|case| &case.steps)
        .any(|step| matches!(step.task, Task::Echo { .. }))
    {
        return Err(
            "An Agent-authored test needs a product task. Echo is a synthetic fixture.".into(),
        );
    }
    for (origin, source) in changes
        .actions
        .iter_mut()
        .map(|v| (&mut v.origin, &v.source))
        .chain(
            changes
                .behaviors
                .iter_mut()
                .map(|v| (&mut v.origin, &v.source)),
        )
        .chain(changes.cases.iter_mut().map(|v| (&mut v.origin, &v.source)))
    {
        if *origin == Origin::Approved || source.trim().is_empty() {
            return Err(
                "Agent-authored entries require a source and cannot claim approval.".into(),
            );
        }
        // Omitted origin defaults to Manual on the general API only.
        *origin = Origin::Inferred;
    }
    // A missing field in a stored record predates attribution and stays
    // protected. A missing field on a new Agent proposal has a known author.
    for origin in changes
        .hosts
        .iter_mut()
        .map(|v| &mut v.origin)
        .chain(changes.resources.iter_mut().map(|v| &mut v.origin))
        .chain(changes.dimensions.iter_mut().map(|v| &mut v.origin))
        .chain(changes.matrices.iter_mut().map(|v| &mut v.origin))
        .chain(changes.campaigns.iter_mut().map(|v| &mut v.origin))
        .chain(changes.programs.iter_mut().map(|v| &mut v.origin))
    {
        if origin.is_some_and(|value| value != Origin::Inferred) {
            return Err("An Agent cannot claim manual authorship or approval.".into());
        }
        *origin = Some(Origin::Inferred);
    }
    if changes.hosts.iter().any(|h| !h.binding.is_empty())
        || changes.resources.iter().any(|r| !r.disabled)
    {
        return Err(
            "Agents may propose only unbound Hosts and disabled resource requirements.".into(),
        );
    }
    if changes.campaigns.iter().any(|c| c.retired) {
        return Err("Retire Campaigns directly in the Target.".into());
    }
    if !changes.programs.is_empty() {
        let roles = catalog().roles;
        for p in &changes.programs {
            if let Some(prior) = current.programs.iter().find(|old| old.key == p.key)
                && (p.active || prior.kind != p.kind || prior.parent != p.parent)
            {
                return Err(
                    "Keep a revised Program inactive and retain its kind and parent.".into(),
                );
            }
            let from_release = roles
                .iter()
                .any(|r| r.key == p.parent && r.kind == p.kind.to_string());
            let from_target = current
                .programs
                .iter()
                .any(|r| r.key == p.parent && r.kind == p.kind);
            if roles.iter().any(|r| r.key == p.key)
                || !(from_release || from_target)
                || (p.kind == ProgramKind::Recovery && p.active)
            {
                return Err("Clone a compatible extension under a new key. Recovery activation requires a human.".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
