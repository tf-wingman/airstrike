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
use serde_json::Value;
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
    let original = match proposal.target {
        Target::Case => serde_json::to_value(serde_json::from_slice::<Case>(&bytes)?)?,
        Target::Suite => serde_json::to_value(serde_json::from_slice::<Suite>(&bytes)?)?,
        Target::None => bail!("No edit was proposed."),
    };
    let mut preview = proposal.preview(original.clone(), &context.variant, &context.check_id)?;
    preview.value = match proposal.target {
        Target::Case => {
            let case: Case = serde_json::from_value(preview.value)?;
            case.validate(Mode::Draft)?;
            serde_json::to_value(case)?
        }
        Target::Suite => {
            let suite: Suite = serde_json::from_value(preview.value)?;
            suite.validate()?;
            serde_json::to_value(suite)?
        }
        Target::None => unreachable!(),
    };
    ensure!(
        preview.value != original,
        "The proposal leaves the record unchanged."
    );
    let encoded = serde_json::to_string(&(&preview.value, &preview.changes, proposal))?;
    ensure!(
        !encoded.contains("\\u0000") && redact(&encoded) == encoded,
        "Remove private or unsupported values before editing."
    );
    Ok((path, preview))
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
    use serde_json::json;

    fn example() -> (tempfile::TempDir, Repo, Context, Proposal) {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let repo = Repo::open(&app, None, &tmp.path().join("tests")).unwrap();
        let head = repo.init().unwrap();
        let case = json!({"schema_version":1,"id":"read","revision":1,"title":"Read","suite_id":"documents"});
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
