//! A later implementation commit can carry an accepted design. Conversely,
//! changing a pinned fixture without changing its label must invalidate review.

use airstrike_cases::{Case, Mode, Suite};
use airstrike_repo::Repo;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Resolve rule literals only for the selected snapshot. The committed
/// description and the review fingerprint keep the original reference.
pub(super) fn with_rules(repo: &Repo, revision: &str, case: &Case) -> Result<Case> {
    case.with_rule_values(|path| Ok(serde_json::from_slice(&repo.read(revision, path)?)?))
}

/// Sources that must stay unchanged while saving a review or reusing code.
pub(super) fn paths(case: &Case) -> impl Iterator<Item = String> + '_ {
    [
        format!("cases/{}.json", case.id),
        format!("suites/{}.json", case.suite_id),
    ]
    .into_iter()
    .chain(case.fixtures.keys().map(|id| format!("fixtures/{id}.json")))
    .chain(
        case.rules
            .keys()
            .map(|id| format!("fixtures/rules/{id}.json")),
    )
}

/// Cover the complete typed case, shared setup and boundary, then every
/// definition in the case's ordered fixture and rule maps. Suite membership
/// and native test code outside this design have separate change histories.
pub(super) fn digest(
    repo: &Repo,
    revision: &str,
    case: &Case,
    suite: &Suite,
) -> Result<sha2::digest::Output<Sha256>> {
    ensure!(
        suite.id == case.suite_id && suite.case_ids.contains(&case.id),
        "The primary suite does not include this case."
    );
    if !case.rules.is_empty() {
        with_rules(repo, revision, case)?;
    }
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(case, &suite.setup, &suite.boundary))?);
    for (folder, references) in [
        ("fixtures", &case.fixtures),
        ("fixtures/rules", &case.rules),
    ] {
        for (id, version) in references {
            let path = format!("{folder}/{id}.json");
            let bytes = repo
                .read(revision, &path)
                .with_context(|| format!("Missing {path}."))?;
            let asset: Value = serde_json::from_slice(&bytes)
                .with_context(|| format!("Invalid JSON in {path}."))?;
            ensure!(
                asset["id"] == id.as_str() && asset["version"] == version.as_str(),
                "{path} must name {id} at version {version}."
            );
            hash.update(Sha256::digest(bytes));
        }
    }
    Ok(hash.finalize())
}

/// Rebuild one review fingerprint without loading the project's complete tree.
pub(super) fn fingerprint(
    repo: &Repo,
    revision: &str,
    case: &Case,
) -> Result<sha2::digest::Output<Sha256>> {
    let bytes = repo.read(revision, &format!("suites/{}.json", case.suite_id))?;
    let suite: Suite = serde_json::from_slice(&bytes)?;
    suite.validate()?;
    digest(repo, revision, case, &suite)
}

/// Use the exact case and pinned inputs from the historical run snapshot.
pub(crate) fn design_digest(repo: &Repo, revision: &str, case_id: &str) -> Result<String> {
    ensure!(
        !case_id.starts_with(super::JOURNEY),
        "Procedures have no case review."
    );
    let case = super::edit::read_case(repo, revision, case_id)?;
    case.validate(Mode::Draft)?;
    Ok(format!("{:x}", fingerprint(repo, revision, &case)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_repo::Change;
    use serde_json::json;

    #[test]
    fn a_reused_version_label_cannot_hide_changed_rule_or_fixture_content() {
        let scratch = tempfile::tempdir().unwrap();
        let app = scratch.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let repo = Repo::open(&app, None, &scratch.path().join("product-tests")).unwrap();
        let base = repo.init().unwrap();
        let mut case: Case = serde_json::from_value(json!({
            "schema_version":1, "id":"read","revision":1, "title":"Read", "suite_id":"search",
            "fixtures":{"account":"v2"},"rules":{"allowed":"v1"}
        }))
        .unwrap();
        let mut suite: Suite = serde_json::from_value(json!({
            "schema_version":1,"id":"search","revision":1,"title":"Search",
            "purpose":"Read", "boundary":"API","setup":"Create an account.","case_ids":["read"]
        }))
        .unwrap();

        let fixture = |role: &str| {
            Change::write(
                "fixtures/account.json",
                json!({"id":"account","version":"v2","role":role}).to_string(),
            )
        };
        let rule = |allowed: bool| {
            Change::write(
                "fixtures/rules/allowed.json",
                json!({"id":"allowed","version":"v1","allowed":allowed}).to_string(),
            )
        };

        assert!(digest(&repo, &base, &case, &suite).is_err());
        let pinned = repo
            .commit(
                &base,
                "Writer",
                "Add inputs",
                &[fixture("editor"), rule(true)],
            )
            .unwrap();
        let original = digest(&repo, &pinned, &case, &suite).unwrap();
        let implemented = repo
            .commit(
                &pinned,
                "Writer",
                "Implement checks",
                &[Change::write("tests/read.py", "# Use the API")],
            )
            .unwrap();
        suite.case_ids.push("other".into());
        suite.revision += 1;
        assert_eq!(
            original,
            digest(&repo, &implemented, &case, &suite).unwrap()
        );
        let changed = repo
            .commit(
                &implemented,
                "Writer",
                "Change account",
                &[fixture("viewer")],
            )
            .unwrap();
        assert_ne!(original, digest(&repo, &changed, &case, &suite).unwrap());
        let rule_change = repo
            .commit(
                &changed,
                "Writer",
                "Change rule",
                &[fixture("editor"), rule(false)],
            )
            .unwrap();
        assert_ne!(
            original,
            digest(&repo, &rule_change, &case, &suite).unwrap()
        );
        assert_eq!(original, digest(&repo, &pinned, &case, &suite).unwrap());
        case.fixtures.insert("account".into(), "v3".into());
        assert!(digest(&repo, &pinned, &case, &suite).is_err());
        case.fixtures.insert("account".into(), "v2".into());
        suite.setup = "Use a different account.".into();
        assert_ne!(original, digest(&repo, &pinned, &case, &suite).unwrap());
    }
}
