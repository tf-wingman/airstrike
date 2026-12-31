//! A proposal is an immutable set of field changes. Recreate it from the
//! pinned record before applying or reconciling a write.

use super::{
    edits::{Preview, Proposal, Target},
    request::Context,
};
use crate::assets::{self, Actor, Edit};
use airstrike_cases::{Case, Mode, Suite};
use airstrike_discovery::redact;
use airstrike_repo::Repo;
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::btree_map::Entry;
use uuid::Uuid;

pub(super) fn prepare(
    repo: &Repo,
    context: &Context,
    proposal: &Proposal,
) -> Result<(String, Preview)> {
    ensure!(
        !context.dirty,
        "Resolve unsaved edits and send a new request."
    );
    ensure!(
        !context.revision.is_empty(),
        "Reload the record with its Git revision."
    );
    let path = proposal.path(&context.case_id, &context.suite)?;
    let bytes = repo.read(&context.revision, &path)?;
    let edit = |value| proposal.preview(value, &context.variant, &context.check_id);
    let preview = match proposal.target {
        Target::Case => {
            let original: Case = serde_json::from_slice(&bytes)?;
            let mut preview = edit(serde_json::to_value(&original)?)?;
            let mut case: Case = serde_json::from_value(preview.value.take())?;
            split_expectations(&original, &mut case, &mut preview)?;
            case.validate(Mode::Draft)?;
            ensure!(case != original, "The proposal leaves the case unchanged.");
            preview.value = serde_json::to_value(case)?;
            preview
        }
        Target::Suite => {
            let original: Suite = serde_json::from_slice(&bytes)?;
            let mut preview = edit(serde_json::to_value(&original)?)?;
            let suite: Suite = serde_json::from_value(preview.value)?;
            suite.validate()?;
            ensure!(
                suite != original,
                "The proposal leaves the suite unchanged."
            );
            preview.value = serde_json::to_value(suite)?;
            preview
        }
        Target::None => bail!("No edit was proposed."),
    };
    let encoded = serde_json::to_string(&(&preview.value, &preview.changes, proposal))?;
    ensure!(
        !encoded.contains("\\u0000") && redact(&encoded) == encoded,
        "Remove private or unsupported values before editing."
    );
    Ok((path, preview))
}

/// A check has one shared expectation or separate variant values. Preserve
/// the original expression (even null or an input reference) in every other
/// row. Only the backend can add these implied edits outside the selection.
fn split_expectations(original: &Case, case: &mut Case, preview: &mut Preview) -> Result<()> {
    for old in original.checks() {
        let Some(shared) = &old.expected else {
            continue;
        };
        let mut overrides = case
            .variants
            .iter()
            .filter_map(|v| v.expected.get(&old.id))
            .peekable();
        if overrides.peek().is_none() {
            continue;
        }
        ensure!(
            overrides.any(|value| value != shared),
            "The selected expectation already has this value."
        );
        let (step, check) = case
            .steps
            .iter_mut()
            .find_map(|step| {
                step.checks
                    .iter_mut()
                    .find(|c| c.id == old.id)
                    .map(|c| (&step.id, c))
            })
            .ok_or_else(|| anyhow::anyhow!("The selected check was removed."))?;
        ensure!(
            check.expected.as_ref() == Some(shared),
            "Change either the shared expectation or individual variants in one request."
        );
        check.expected = None;
        preview.confirm = true;
        preview.changes.push(json!({
            "field": format!("/steps/{step}/checks/{}/expected", old.id),
            "before": shared, "after": {"$absent":true}
        }));
        for variant in &mut case.variants {
            if let Entry::Vacant(entry) = variant.expected.entry(old.id.clone()) {
                entry.insert(shared.clone());
                preview.changes.push(json!({
                    "field": format!("/variants/{}/expected/{}", variant.id, old.id),
                    "before": {"$absent":true}, "after": shared
                }));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, serde::Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Decision {
    Apply,
    Confirm,
    Cancel,
}

/// A Git commit can survive an interrupted SQL update. In that case return its
/// original revision, even after other edits. Never save the proposal twice.
pub(super) fn resolve(
    repo: &Repo,
    user: &str,
    turn_id: Uuid,
    context: &Context,
    proposal: &Proposal,
    changes: &Value,
    decision: Decision,
) -> Result<Option<String>> {
    let (path, preview) = prepare(repo, context, proposal)?;
    ensure!(
        changes.as_array() == Some(&preview.changes),
        "The proposal changed. Send a new request."
    );
    let base = &context.revision;
    let head = repo.head()?;
    let reason = format!("Edit {path} with the Coordinator\n\nCoordinator-Turn: {turn_id}");
    if head != *base {
        let marker = format!("{reason}\n\nBase-Revision: {base}");
        for revision in repo.history_at(&head, &path, usize::MAX)? {
            if revision.author == user && revision.message.trim_end() == marker {
                let saved: Value = serde_json::from_slice(&repo.read(&revision.revision, &path)?)?;
                let mut expected = preview.value.clone();
                let version = expected["revision"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("Missing record version."))?;
                expected["revision"] = (version + 1).into();
                ensure!(
                    saved == expected,
                    "The previous write could not be verified."
                );
                return Ok(Some(revision.revision));
            }
        }
    }
    if matches!(decision, Decision::Cancel) {
        return Ok(None);
    }
    ensure!(
        !preview.confirm || matches!(decision, Decision::Confirm),
        "This edit requires confirmation."
    );
    if head != *base && repo.read(&head, &path).ok() != repo.read(base, &path).ok() {
        bail!(assets::Stale);
    }
    let edit = Edit {
        path,
        base: base.clone(),
        reason,
        value: preview.value,
    };
    let saved = assets::save(repo, user, &edit, Actor::Coordinator)?;
    Ok(Some(saved.revision))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;

    fn example() -> (tempfile::TempDir, Repo, Context, Proposal) {
        example_with_shared(json!(200))
    }

    fn example_with_shared(expected: Value) -> (tempfile::TempDir, Repo, Context, Proposal) {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let repo = Repo::open(&app, None, &tmp.path().join("tests")).unwrap();
        let head = repo.init().unwrap();
        let case = json!({
            "schema_version":1,"id":"read","revision":1,"title":"Read","suite_id":"documents",
            "variants":[{"id":"V1","inputs":{"status":201}},{"id":"V2","inputs":{"status":202}}],
            "steps":[{"id":"request","checks":[{"id":"reply","expected":expected}]}]
        });
        let suite = json!({"schema_version":1,"id":"documents","revision":1,"title":"Documents","purpose":"Store","boundary":"API","setup":"Empty","case_ids":["read"]});
        let revision = repo
            .commit(
                &head,
                "Writer",
                "Describe access",
                &[
                    Change::write("suites/documents.json", suite.to_string()),
                    Change::write("cases/read.json", case.to_string()),
                ],
            )
            .unwrap();
        let context = Context {
            case_id: "read".into(),
            suite: "documents".into(),
            revision,
            ..Default::default()
        };
        let proposal: Proposal = serde_json::from_value(json!({
            "target":"case","id":"read","confirm":false,
            "changes":[{"field":"/title","action":"set","value_json":"\"Read a record\""}]
        }))
        .unwrap();
        (tmp, repo, context, proposal)
    }

    fn change_reply(context: &mut Context) -> Proposal {
        context.variant = "V2".into();
        context.check_id = "reply".into();
        serde_json::from_value(json!({
            "target":"case","id":"read","confirm":false,
            "changes":[{"field":"/variants/V2/expected/reply","action":"set","value_json":"403"}]
        }))
        .unwrap()
    }

    #[test]
    fn changing_one_shared_result_preserves_the_other_variant_in_one_confirmed_revision() {
        let (_tmp, repo, mut context, _) = example();
        let p = change_reply(&mut context);
        let (path, preview) = prepare(&repo, &context, &p).unwrap();
        assert!(preview.confirm);
        let changes = json!(preview.changes);
        assert_eq!(
            changes,
            json!([
                {"field":"/variants/V2/expected/reply","before":{"$absent":true},"after":403},
                {"field":"/steps/request/checks/reply/expected","before":200,"after":{"$absent":true}},
                {"field":"/variants/V1/expected/reply","before":{"$absent":true},"after":200}
            ])
        );
        let turn = Uuid::now_v7();
        let save = |decision| resolve(&repo, "Reader", turn, &context, &p, &changes, decision);
        assert!(save(Decision::Apply).is_err());
        assert_eq!(repo.head().unwrap(), context.revision);
        let revision = save(Decision::Confirm).unwrap().unwrap();
        let read = |rev: &str| -> Case {
            serde_json::from_slice(&repo.read(rev, &path).unwrap()).unwrap()
        };
        let old = read(&context.revision);
        let new = read(&revision);
        assert_eq!(new.revision, old.revision + 1);
        assert!(new.steps[0].checks[0].expected.is_none());
        let reply = |case: &Case, row| {
            case.resolve(row).unwrap().steps[0].checks[0]
                .expected
                .clone()
        };
        assert_eq!(reply(&old, "V1"), Some(json!(200)));
        assert_eq!(reply(&old, "V2"), Some(json!(200)));
        assert_eq!(reply(&new, "V1"), Some(json!(200)));
        assert_eq!(reply(&new, "V2"), Some(json!(403)));
    }

    #[test]
    fn a_split_preserves_null_and_input_bindings_and_rejects_a_conflicting_removal() {
        for (shared, resolved) in [
            (Value::Null, Value::Null),
            (json!({"$input":"status"}), json!(201)),
        ] {
            let (_tmp, repo, mut context, _) = example_with_shared(shared.clone());
            let mut p = change_reply(&mut context);
            let (_, preview) = prepare(&repo, &context, &p).unwrap();
            let case: Case = serde_json::from_value(preview.value).unwrap();
            assert_eq!(case.variants[0].expected.get("reply"), Some(&shared));
            assert_eq!(
                case.resolve("V1").unwrap().steps[0].checks[0].expected,
                Some(resolved)
            );
            p.changes.push(
                serde_json::from_value(json!({
                    "field":"/steps/request/checks/reply/expected","action":"remove","value_json":""
                }))
                .unwrap(),
            );
            assert!(prepare(&repo, &context, &p).is_err());
        }
    }

    #[test]
    fn a_retry_reconciles_the_exact_commit_instead_of_repeating_a_change() {
        let (_tmp, repo, context, p) = example();
        let changes = json!(prepare(&repo, &context, &p).unwrap().1.changes);
        let turn = Uuid::now_v7();
        let save = |id, decision| resolve(&repo, "Reader", id, &context, &p, &changes, decision);
        let revision = save(turn, Decision::Apply).unwrap().unwrap();
        let next = repo
            .commit(
                &revision,
                "Writer",
                "Another asset",
                &[Change::write("docs/note.md", "Note")],
            )
            .unwrap();
        assert_eq!(save(turn, Decision::Apply).unwrap(), Some(revision.clone()));
        assert_eq!(save(turn, Decision::Cancel).unwrap(), Some(revision));
        assert!(
            save(Uuid::now_v7(), Decision::Apply)
                .unwrap_err()
                .is::<assets::Stale>()
        );
        assert_eq!(repo.head().unwrap(), next);
        let current: Case =
            serde_json::from_slice(&repo.read(&next, "cases/read.json").unwrap()).unwrap();
        assert_eq!(
            (current.title.as_str(), current.revision),
            ("Read a record", 2)
        );
    }

    #[test]
    fn changes_are_scoped_to_the_pinned_revision_and_displayed_diff() {
        let (_tmp, repo, mut context, mut p) = example();
        p.confirm = true;
        let changes = json!(prepare(&repo, &context, &p).unwrap().1.changes);
        let turn = Uuid::now_v7();
        let save =
            |diff: &Value, decision| resolve(&repo, "Reader", turn, &context, &p, diff, decision);
        assert!(save(&changes, Decision::Apply).is_err());
        assert!(save(&json!([]), Decision::Confirm).is_err());
        assert_eq!(save(&changes, Decision::Cancel).unwrap(), None);
        assert_eq!(repo.head().unwrap(), context.revision);
        assert!(save(&changes, Decision::Confirm).unwrap().is_some());
        context.dirty = true;
        assert!(prepare(&repo, &context, &p).is_err());
    }
}
