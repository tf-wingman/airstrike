//! A human's exact approval command is interpreted without a model call.
//! Origin records endorsement of a definition, never an execution grant.

use airstrike_core::validation::valid_key;
use airstrike_model::{AgentRole, Definition, Origin};

use super::author::Outcome;

pub(super) fn approve(
    role: AgentRole,
    prompt: &str,
    current: &Definition,
    revision: i32,
) -> Result<Option<Outcome>, String> {
    let mut words = prompt.split_whitespace();
    if words.next() != Some("/approve") {
        return Ok(None);
    }
    if role != AgentRole::Coordinator {
        return Err("Use the Coordinator for explicit approvals.".into());
    }
    let usage = "Use /approve action, /approve behavior or /approve case followed by one key.";
    let (Some(kind), Some(key)) = (words.next(), words.next()) else {
        return Err(usage.into());
    };
    if let Some(expected) = words.next() {
        let requested = expected
            .strip_prefix('@')
            .and_then(|number| number.parse::<i32>().ok())
            .filter(|number| *number > 0 && words.next().is_none())
            .ok_or(usage)?;
        if requested != revision {
            return Err("The Target revision changed. Review the entry before approving.".into());
        }
    }
    if !valid_key(key) {
        return Err(usage.into());
    }
    let mut next = current.clone();
    let origin = match kind {
        "action" => next
            .actions
            .iter_mut()
            .find(|a| a.key == key)
            .map(|a| &mut a.origin),
        "behavior" => next
            .behaviors
            .iter_mut()
            .find(|b| b.key == key)
            .map(|b| &mut b.origin),
        "case" => next
            .cases
            .iter_mut()
            .find(|c| c.key == key)
            .map(|c| &mut c.origin),
        _ => return Err(usage.into()),
    }
    .ok_or("No matching entry in this Target revision.")?;
    let changed = *origin != Origin::Approved;
    *origin = Origin::Approved;
    Ok(Some(Outcome {
        answer: if changed {
            format!("Approved {kind} {key}.")
        } else {
            format!("The {kind} {key} is already approved.")
        },
        changes: changed.then_some(next),
        launch: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentRole::Coordinator;
    use airstrike_model::{Action, Behavior};

    #[test]
    fn explicit_endorsement_matches_only_one_collection_and_key() {
        let mut def = Definition::default();
        def.actions.push(Action {
            key: "save".into(),
            ..Default::default()
        });
        def.behaviors.push(Behavior {
            key: "save".into(),
            origin: Origin::Inferred,
            ..Default::default()
        });
        let command = "/approve behavior save @2";
        assert!(approve(Coordinator, command, &def, 3).is_err());
        let result = approve(Coordinator, command, &def, 2).unwrap().unwrap();
        let revised = result.changes.unwrap();
        assert!(result.launch.is_none());
        assert_eq!(revised.behaviors[0].origin, Origin::Approved);
        assert_eq!(revised.actions, def.actions);
        assert_eq!(def.behaviors[0].origin, Origin::Inferred);
        assert!(
            approve(Coordinator, "/approve behavior save", &revised, 3)
                .unwrap()
                .unwrap()
                .changes
                .is_none()
        );
    }

    #[test]
    fn approval_cannot_be_inferred_from_quoted_text_or_extended_to_a_grant() {
        let def = Definition::default();
        assert!(
            approve(Coordinator, "What does /approve mean?", &def, 1)
                .unwrap()
                .is_none()
        );
        assert!(approve(AgentRole::Analyst, "/approve action save", &def, 1).is_err());
        for request in [
            "/approve host worker",
            "/approve action missing",
            "/approve case all override",
        ] {
            assert!(approve(Coordinator, request, &def, 1).is_err());
        }
    }
}
