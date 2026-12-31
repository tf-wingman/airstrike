//! A single edit path for direct user changes and Coordinator proposals.
//! The server chooses the writable document type and increments the revision.

use airstrike_cases::{Case, Mode, Procedure, ProcedureAction, Suite};
use airstrike_discovery::redact;
use airstrike_repo::{Change, Repo};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Actor {
    User,
    Coordinator,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    pub base: String,
    pub path: String,
    pub value: Value,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Saved {
    pub revision: String,
    pub path: String,
    pub value: Value,
}

#[derive(Debug)]
pub(crate) struct Stale;

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The record revision changed. Reload the record before editing it.")
    }
}

impl std::error::Error for Stale {}

/// Reject recognizable credentials before writing. Masking an input in place
/// would silently change the expected behavior that the user reviewed.
pub(super) fn public_text(text: &str) -> Result<()> {
    ensure!(
        !text.contains('\0') && redact(text) == text,
        "Remove credentials and use a reference to a test resource."
    );
    Ok(())
}

/// Validate the entire edit before touching the checkout. A case and its change
/// to primary suite membership are a single Git commit.
pub(crate) fn save(repo: &Repo, user: &str, edit: &Edit, actor: Actor) -> Result<Saved> {
    public_text(&edit.reason)?;
    public_text(&serde_json::to_string_pretty(&edit.value)?)?;
    let mut changes = Vec::new();
    let base = &edit.base;
    let (change, value) = match edit.path.split_once('/') {
        Some(("cases", _)) => {
            let mut case: Case = serde_json::from_value(edit.value.clone())?;
            ensure!(
                !case.id.starts_with(super::JOURNEY),
                "IDs starting with journey. are reserved for procedures."
            );
            case.validate(Mode::Draft)?;
            let previous: Option<Case> = prior(repo, edit, "cases", &case.id)?;
            case.revision = next(
                case.revision,
                previous.as_ref().map(|c| (c.revision, c == &case)),
            )?;
            if let Some(old) = previous.as_ref()
                && old.suite_id != case.suite_id
            {
                membership(repo, base, &old.suite_id, &case.id, false, &mut changes)?;
            }
            membership(repo, base, &case.suite_id, &case.id, true, &mut changes)?;
            edited(&edit.path, &case)?
        }
        Some(("suites", _)) => {
            let mut suite: Suite = serde_json::from_value(edit.value.clone())?;
            suite.validate()?;
            let previous: Option<Suite> = prior(repo, edit, "suites", &suite.id)?;
            suite.revision = next(
                suite.revision,
                previous.as_ref().map(|s| (s.revision, s == &suite)),
            )?;
            for id in &suite.case_ids {
                read_case(repo, base, id)?;
            }
            if let Some(old) = previous {
                for id in old
                    .case_ids
                    .iter()
                    .filter(|id| !suite.case_ids.contains(id))
                {
                    let case = read_case(repo, base, id)?;
                    ensure!(
                        case.suite_id != suite.id,
                        "Move {id} to another primary suite first."
                    );
                }
            }
            edited(&edit.path, &suite)?
        }
        Some(("procedures", _)) if actor == Actor::User => {
            let mut procedure: Procedure = serde_json::from_value(edit.value.clone())?;
            resolve_procedure(repo, base, &procedure)?;
            let previous: Option<Procedure> = prior(repo, edit, "procedures", &procedure.id)?;
            procedure.revision = next(
                procedure.revision,
                previous.as_ref().map(|p| (p.revision, p == &procedure)),
            )?;
            edited(&edit.path, &procedure)?
        }
        _ => bail!("This actor cannot write that type of asset."),
    };
    changes.push(change);
    let revision = repo.commit(base, user, &edit.reason, &changes)?;
    Ok(Saved {
        revision,
        path: edit.path.clone(),
        value,
    })
}

// Use the same field order as the designer for Git. A JSON Value would sort
// the keys and turn a one-field edit into a rewrite of the entire record.
fn edited(path: &str, record: &impl Serialize) -> Result<(Change, Value)> {
    Ok((document(path, record)?, serde_json::to_value(record)?))
}

pub(super) fn document(path: &str, value: &impl Serialize) -> Result<Change> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(Change::write(path, bytes))
}

fn prior<T: DeserializeOwned>(repo: &Repo, edit: &Edit, kind: &str, id: &str) -> Result<Option<T>> {
    ensure!(
        edit.path == format!("{kind}/{id}.json"),
        "The file name must match the record ID."
    );
    if !repo.list(&edit.base, kind)?.contains(&edit.path) {
        return Ok(None);
    }
    let data = repo.read(&edit.base, &edit.path)?;
    let previous: Value = serde_json::from_slice(&data)?;
    ensure!(
        previous["id"] == id,
        "The stored ID does not match its path."
    );
    Ok(Some(serde_json::from_slice(&data)?))
}

fn next(submitted: u32, previous: Option<(u32, bool)>) -> Result<u32> {
    match previous {
        None if submitted == 1 => Ok(1),
        Some((number, _)) if submitted != number => bail!(Stale),
        Some((_, true)) => Ok(submitted),
        Some((_, false)) => submitted.checked_add(1).context("Revision limit reached."),
        None => bail!(Stale),
    }
}

fn membership(
    repo: &Repo,
    base: &str,
    suite_id: &str,
    case_id: &str,
    add: bool,
    changes: &mut Vec<Change>,
) -> Result<()> {
    let path = format!("suites/{suite_id}.json");
    let data = repo
        .read(base, &path)
        .with_context(|| format!("Suite {suite_id} is unavailable."))?;
    let mut suite: Suite = serde_json::from_slice(&data)?;
    ensure!(
        suite.id == suite_id,
        "The suite ID does not match its path."
    );
    suite.validate()?;
    if suite.case_ids.iter().any(|id| id == case_id) == add {
        return Ok(());
    }
    if add {
        suite.case_ids.push(case_id.into());
    } else {
        suite.case_ids.retain(|id| id != case_id);
    }
    suite.revision = suite
        .revision
        .checked_add(1)
        .context("Suite revision limit reached.")?;
    changes.push(document(&path, &suite)?);
    Ok(())
}

pub(super) fn read_case(repo: &Repo, base: &str, id: &str) -> Result<Case> {
    let bytes = repo
        .read(base, &format!("cases/{id}.json"))
        .with_context(|| format!("Case {id} is unavailable."))?;
    let case: Case = serde_json::from_slice(&bytes)?;
    ensure!(case.id == id, "The case ID does not match its path.");
    Ok(case)
}

pub(super) fn resolve_procedure(
    repo: &Repo,
    base: &str,
    procedure: &Procedure,
) -> Result<Vec<ProcedureAction>> {
    procedure_actions(repo, base, procedure, |_, case| Ok(case))
}

pub(super) fn review_procedure(
    repo: &Repo,
    base: &str,
    procedure: &Procedure,
) -> Result<Vec<ProcedureAction>> {
    procedure_actions(repo, base, procedure, |sha, case| {
        super::design::with_rules(repo, sha, &case)
    })
}

fn procedure_actions(
    repo: &Repo,
    base: &str,
    procedure: &Procedure,
    prepare: impl Fn(&str, Case) -> Result<Case>,
) -> Result<Vec<ProcedureAction>> {
    let mut cases = Vec::new();
    let mut seen = BTreeSet::new();
    for step in &procedure.steps {
        if seen.insert((&step.case_id, step.revision)) {
            let path = format!("cases/{}.json", step.case_id);
            let (sha, case) = pinned_case(repo, base, &path, step.revision)?;
            cases.push(prepare(&sha, case)?);
        }
    }
    procedure.resolve(&cases)
}

/// Resolve a numbered case relative to the selected historical snapshot.
/// A newer edit to that case must not redirect a procedure to its new steps.
pub(super) fn pinned_case(
    repo: &Repo,
    base: &str,
    path: &str,
    number: u32,
) -> Result<(String, Case)> {
    let id = path
        .strip_prefix("cases/")
        .and_then(|s| s.strip_suffix(".json"))
        .filter(|s| !s.contains('/'))
        .context("Expected a case file.")?;
    ensure!(number > 0, "Expected a positive case revision.");
    // Shared setup, fixtures and rules can change without editing this case.
    // Keep the selected snapshot for both the procedure and its case link.
    if let Ok(case) = read_case(repo, base, id)
        && case.revision == number
    {
        return Ok((base.to_owned(), case));
    }
    for item in repo.history_at(base, path, usize::MAX)? {
        // A deletion or malformed later draft must not hide a valid older case.
        if let Ok(case) = read_case(repo, &item.revision, id)
            && case.revision == number
        {
            return Ok((item.revision, case));
        }
    }
    bail!("Case {id} revision {number} is unavailable in this history.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn suite(id: &str) -> Value {
        json!({
            "schema_version": 1, "id": id, "revision": 1, "title": id,
            "purpose": "Read a public record.", "boundary": "Service",
            "setup": "Seed one record.", "case_ids": []
        })
    }

    fn case() -> Value {
        json!({
            "schema_version": 1, "id": "read", "revision": 1, "title": "Read",
            "suite_id": "search"
        })
    }

    fn edit(base: &str, path: &str, value: Value) -> Edit {
        Edit {
            path: path.into(),
            value,
            base: base.into(),
            reason: "Clarify the read guarantee".into(),
        }
    }

    fn setup() -> (tempfile::TempDir, Repo, String) {
        let scratch = tempfile::tempdir().unwrap();
        let app = scratch.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let repo = Repo::open(&app, None, &scratch.path().join("product-tests")).unwrap();
        let mut base = repo.init().unwrap();
        for id in ["search", "detail"] {
            let request = edit(&base, &format!("suites/{id}.json"), suite(id));
            base = save(&repo, "Reviewer", &request, Actor::User)
                .unwrap()
                .revision;
        }
        (scratch, repo, base)
    }

    fn get(repo: &Repo, sha: &str, path: &str) -> Value {
        serde_json::from_slice(&repo.read(sha, path).unwrap()).unwrap()
    }

    #[test]
    fn a_title_edit_changes_only_the_title_and_revision_of_a_generated_case() {
        let (_scratch, repo, base) = setup();
        let path = "cases/read.json";
        let record: Case = serde_json::from_value(case()).unwrap();
        let mut output = airstrike_harness::Output::default();
        output.put_json(path, &record).unwrap();
        let generated = &output.files[path];
        let base = repo
            .commit(
                &base,
                "Designer",
                "Describe",
                &[Change::write(path, generated.as_bytes())],
            )
            .unwrap();
        let mut request = edit(&base, path, case());
        request.value["title"] = json!("Read a record");
        let saved = save(&repo, "Reviewer", &request, Actor::Coordinator).unwrap();
        let after = repo.read(&saved.revision, path).unwrap();
        assert_eq!(
            after,
            generated
                .replace("\"revision\": 1", "\"revision\": 2")
                .replace("\"title\": \"Read\"", "\"title\": \"Read a record\"")
                .as_bytes()
        );
    }

    #[test]
    fn procedure_link_keeps_the_selected_setup_when_the_case_number_matches() -> Result<()> {
        let (_scratch, repo, base) = setup();
        let draft = edit(&base, "cases/read.json", case());
        let first = save(&repo, "Reviewer", &draft, Actor::User)?;
        let path = "suites/search.json";
        let mut suite = edit(&first.revision, path, get(&repo, &first.revision, path));
        suite.value["setup"] = json!("Seed two records.");
        let snapshot = save(&repo, "Reviewer", &suite, Actor::User)?;
        let mut later = edit(&snapshot.revision, &draft.path, case());
        later.value["title"] = json!("Read a record");
        let head = save(&repo, "Reviewer", &later, Actor::User)?;

        let (sha, pinned) = pinned_case(&repo, &snapshot.revision, &draft.path, 1)?;
        assert_eq!(sha, snapshot.revision);
        assert_eq!(get(&repo, &sha, path)["setup"], suite.value["setup"]);
        assert_eq!(pinned.title, "Read");
        assert!(pinned_case(&repo, &sha, &draft.path, 2).is_err());
        assert_eq!(
            pinned_case(&repo, &head.revision, &draft.path, 1)?.1,
            pinned
        );
        Ok(())
    }

    #[test]
    fn edit_and_move_preserve_history_and_keep_membership_atomic() {
        let (_scratch, repo, base) = setup();
        let draft = edit(&base, "cases/read.json", case());
        let first = save(&repo, "Reviewer", &draft, Actor::Coordinator).unwrap();
        assert_eq!(
            get(&repo, &first.revision, "suites/search.json")["case_ids"],
            json!(["read"])
        );
        let mut moved = edit(&first.revision, &draft.path, case());
        moved.value["suite_id"] = json!("detail");
        let second = save(&repo, "Reviewer", &moved, Actor::User).unwrap();
        assert_eq!(second.value["revision"], 2);
        let search = get(&repo, &second.revision, "suites/search.json");
        let detail = get(&repo, &second.revision, "suites/detail.json");
        assert_eq!(search["case_ids"], json!([]));
        assert_eq!(search["revision"], 3);
        assert_eq!(detail["case_ids"], json!(["read"]));
        assert_eq!(detail["revision"], 2);
        let (sha, old) = pinned_case(&repo, &second.revision, &draft.path, 1).unwrap();
        assert_eq!(sha, first.revision);
        assert_eq!(old.suite_id, "search");
        // Retrying an acknowledged Git write cannot increment either revision.
        let retry = save(&repo, "Reviewer", &moved, Actor::User).unwrap();
        assert_eq!(retry.revision, second.revision);
        let mut orphan = edit(&second.revision, "suites/detail.json", detail);
        orphan.value["case_ids"] = json!([]);
        assert!(save(&repo, "Reviewer", &orphan, Actor::Coordinator).is_err());
        assert_eq!(repo.head().unwrap(), second.revision);
    }

    #[test]
    fn competing_edits_conflict_and_unrelated_edits_survive() {
        let (_scratch, repo, base) = setup();
        let draft = edit(&base, "cases/read.json", case());
        let first = save(&repo, "Reviewer", &draft, Actor::User).unwrap();
        let mut other = edit(&base, "suites/detail.json", suite("detail"));
        other.value["title"] = json!("Updated detail");
        save(&repo, "Reviewer", &other, Actor::User).unwrap();
        let mut correction = edit(&first.revision, &draft.path, case());
        correction.value["title"] = json!("Read record");
        let second = save(&repo, "Reviewer", &correction, Actor::Coordinator).unwrap();
        assert_eq!(
            get(&repo, &second.revision, &other.path)["title"],
            "Updated detail"
        );
        correction.value["title"] = json!("Overwriting title");
        let stale = save(&repo, "Reviewer", &correction, Actor::User).unwrap_err();
        assert!(stale.is::<airstrike_repo::Conflict>());
        correction.base = second.revision.clone();
        let stale = save(&repo, "Reviewer", &correction, Actor::User).unwrap_err();
        assert!(stale.is::<Stale>());
        assert_eq!(repo.head().unwrap(), second.revision);
    }

    #[test]
    fn neither_actor_can_replace_code_or_forge_ids_and_acceptance() {
        let (_scratch, repo, base) = setup();
        for actor in [Actor::User, Actor::Coordinator] {
            let mut reserved = edit(&base, "cases/journey.read.json", case());
            reserved.value["id"] = json!("journey.read");
            assert!(save(&repo, "Reviewer", &reserved, actor).is_err());
            for path in [
                "cases/wrong.json",
                "cases/../tests/read.json",
                "tests/read.json",
                "bindings/read.json",
                "inventories/design.json",
                "scope/plan.json",
                "fixtures/read.json",
                "templates/report.json",
                "runs/read.json",
            ] {
                assert!(save(&repo, "Reviewer", &edit(&base, path, case()), actor).is_err());
            }
            for (field, value) in [
                ("accepted", json!(true)),
                ("revision", json!(5)),
                ("suite_id", json!("unknown")),
            ] {
                let mut invalid = edit(&base, "cases/read.json", case());
                invalid.value[field] = value;
                assert!(save(&repo, "Reviewer", &invalid, actor).is_err());
            }
        }
        let request = edit(&base, "procedures/x.json", case());
        assert!(
            save(&repo, "Reviewer", &request, Actor::Coordinator)
                .unwrap_err()
                .to_string()
                .contains("cannot write")
        );
        assert_eq!(repo.head().unwrap(), base);
    }

    #[test]
    fn refuse_private_values_in_descriptions_and_commit_messages() {
        let (_scratch, repo, base) = setup();
        let mut request = edit(&base, "cases/read.json", case());
        request.value["setup"] = json!("Send Authorization: Bearer sample-only");
        let error = save(&repo, "Reviewer", &request, Actor::User).unwrap_err();
        assert!(error.to_string().contains("credentials"));
        assert!(!error.to_string().contains("sample-only"));
        request.value = case();
        request.reason = "Use password=sample-only".into();
        assert!(save(&repo, "Reviewer", &request, Actor::User).is_err());
        assert_eq!(repo.head().unwrap(), base);
    }
}
