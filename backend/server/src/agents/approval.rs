//! A human's exact approval command is interpreted without a model call.
//! Origin records endorsement of a definition, never an execution grant.

use airstrike_core::validation::valid_key;
use airstrike_model::{Access, AgentRole, Definition, Origin};

use super::author::Outcome;

pub(super) fn approve(
    role: AgentRole,
    prompt: &str,
    current: &Definition,
    revision: i32,
    access: Access,
) -> Result<Option<Outcome>, String> {
    let mut words = prompt.split_whitespace();
    if words.next() != Some("/approve") {
        return Ok(None);
    }
    if role != AgentRole::Coordinator {
        return Err("Use the Coordinator for explicit approvals.".into());
    }
    let usage = "Use /approve <kind> <key> [@revision]. Choose operation, expected_behavior, case, host, resource, parameter, matrix, campaign or program. The aliases action, behavior, expected-behavior and dimension also work.";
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
    // Resolve aliases before checking access so every spelling takes the
    // same permission and eligibility path as the stored collection.
    let (kind, label) = match kind {
        "operation" | "action" => ("action", "operation"),
        "expected_behavior" | "expected-behavior" | "behavior" => ("behavior", "expected behavior"),
        "parameter" | "dimension" => ("dimension", "parameter"),
        "case" => ("case", "test case"),
        "matrix" => ("matrix", "Spec Matrix"),
        _ => (kind, kind),
    };
    if access != Access::Owner
        && matches!(
            kind,
            "host" | "resource" | "dimension" | "matrix" | "campaign" | "program"
        )
    {
        return Err("Only a Target owner can approve this draft.".into());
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
        "host" => next
            .hosts
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, v.binding.is_empty())),
        "resource" => next
            .resources
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, v.disabled)),
        "dimension" => next
            .dimensions
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, true)),
        "matrix" => next
            .matrices
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, true)),
        "campaign" => next
            .campaigns
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, !v.retired)),
        "program" => next
            .programs
            .iter_mut()
            .find(|v| v.key == key)
            .and_then(|v| draft(&mut v.origin, !v.active)),
        _ => return Err(usage.into()),
    }
    .ok_or("No matching entry eligible for approval in this Target revision.")?;
    let changed = *origin != Origin::Approved;
    *origin = Origin::Approved;
    Ok(Some(Outcome {
        answer: if changed {
            format!("Approved {label} {key}.")
        } else {
            format!("The {label} {key} is already approved.")
        },
        changes: changed.then_some(next),
        launch: None,
    }))
}

fn draft(origin: &mut Option<Origin>, eligible: bool) -> Option<&mut Origin> {
    origin
        .as_mut()
        .filter(|value| **value == Origin::Approved || eligible && **value == Origin::Inferred)
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentRole::Coordinator;
    use airstrike_model::{Action, Behavior};

    #[test]
    fn ui_aliases_keep_the_same_approval_scope_and_receipt() {
        let current: Definition = serde_json::from_value(serde_json::json!({
            "actions":[{"key":"save","origin":"inferred"}],
            "behaviors":[{"key":"save","origin":"inferred"}],
            "dimensions":[{"key":"save","origin":"inferred","values":["en"]}]
        }))
        .unwrap();
        for (kind, alias, label) in [
            ("action", "operation", "operation"),
            ("behavior", "expected_behavior", "expected behavior"),
            ("behavior", "expected-behavior", "expected behavior"),
            ("dimension", "parameter", "parameter"),
        ] {
            let command = |word| format!("/approve {word} save @3");
            let apply = |word, access| approve(Coordinator, &command(word), &current, 3, access);
            let legacy = apply(kind, Access::Owner).unwrap().unwrap();
            let new = apply(alias, Access::Owner).unwrap().unwrap();
            assert_eq!(legacy.answer, format!("Approved {label} save."));
            assert_eq!(new.answer, legacy.answer);
            assert_eq!(new.changes, legacy.changes);
            assert_eq!(apply(alias, Access::Operator).is_err(), kind == "dimension");
            assert!(approve(Coordinator, &command(alias), &current, 4, Access::Owner).is_err());
            let revised = new.changes.unwrap();
            let repeated = approve(Coordinator, &command(kind), &revised, 3, Access::Owner)
                .unwrap()
                .unwrap();
            assert!(repeated.changes.is_none());
            assert_eq!(
                repeated.answer,
                format!("The {label} save is already approved.")
            );
        }
    }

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
        assert!(approve(Coordinator, command, &def, 3, Access::Operator).is_err());
        let result = approve(Coordinator, command, &def, 2, Access::Operator)
            .unwrap()
            .unwrap();
        let revised = result.changes.unwrap();
        assert!(result.launch.is_none());
        assert_eq!(revised.behaviors[0].origin, Origin::Approved);
        assert_eq!(revised.actions, def.actions);
        assert_eq!(def.behaviors[0].origin, Origin::Inferred);
        assert!(
            approve(
                Coordinator,
                "/approve behavior save",
                &revised,
                3,
                Access::Operator
            )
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
            approve(
                Coordinator,
                "What does /approve mean?",
                &def,
                1,
                Access::Owner
            )
            .unwrap()
            .is_none()
        );
        assert!(
            approve(
                AgentRole::Analyst,
                "/approve action save",
                &def,
                1,
                Access::Owner
            )
            .is_err()
        );
        for request in [
            "/approve host worker",
            "/approve action missing",
            "/approve case all override",
        ] {
            assert!(approve(Coordinator, request, &def, 1, Access::Owner).is_err());
        }
    }

    #[test]
    fn owners_can_endorse_one_inferred_draft_without_changing_its_settings() {
        let current: Definition = serde_json::from_value(serde_json::json!({
            "hosts":[{"key":"draft","origin":"inferred","test":true}],
            "resources":[{"key":"draft","origin":"inferred","disabled":true}],
            "dimensions":[{"key":"draft","origin":"inferred","values":["en"]}],
            "matrices":[{"key":"draft","origin":"inferred","dimensions":["draft"],
                "variants":[{"config":{"draft":"en"}}]}],
            "campaigns":[{"key":"draft","origin":"inferred"}],
            "programs":[{"key":"draft","origin":"inferred","kind":"parser","parent":"result_parser"}]
        })).unwrap();
        for kind in [
            "host",
            "resource",
            "dimension",
            "matrix",
            "campaign",
            "program",
        ] {
            let command = format!("/approve {kind} draft @7");
            let apply = |def: &Definition, access| approve(Coordinator, &command, def, 7, access);
            assert!(apply(&current, Access::Operator).is_err());
            let next = apply(&current, Access::Owner)
                .unwrap()
                .unwrap()
                .changes
                .unwrap();
            let mut expected = serde_json::to_value(&current).unwrap();
            let group = if kind == "matrix" {
                "matrices".into()
            } else {
                format!("{kind}s")
            };
            expected[&group][0]["origin"] = serde_json::json!("approved");
            assert_eq!(serde_json::to_value(&next).unwrap(), expected);
            assert!(
                apply(&next, Access::Owner)
                    .unwrap()
                    .unwrap()
                    .changes
                    .is_none()
            );
            for protected in [serde_json::Value::Null, serde_json::json!("manual")] {
                expected[&group][0]["origin"] = protected;
                let def = serde_json::from_value(expected.clone()).unwrap();
                assert!(apply(&def, Access::Owner).is_err());
            }
        }
        let mut live = current;
        live.hosts[0].binding = "local".into();
        live.resources[0].disabled = false;
        live.campaigns[0].retired = true;
        live.programs[0].active = true;
        for kind in ["host", "resource", "campaign", "program"] {
            let command = format!("/approve {kind} draft");
            assert!(approve(Coordinator, &command, &live, 8, Access::Owner).is_err());
        }
    }
}
