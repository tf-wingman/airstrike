use super::*;
use crate::assets::snapshot::Decisions;
use airstrike_planner::Budget;
use airstrike_repo::{Change, Conflict};
use serde_json::json;

fn setup() -> Result<(tempfile::TempDir, Repo, String)> {
    let temp = tempfile::tempdir()?;
    let app = temp.path().join("app");
    std::fs::create_dir(&app)?;
    let repo = Repo::open(&app, None, &temp.path().join("product-tests"))?;
    let plan = Plan {
        schema_version: 1,
        catalog_version: airstrike_methods::VERSION,
        source_revision: "product".into(),
        inputs_sha256: None,
        test_revision: repo.init()?,
        budget: Budget {
            max_cases: 4,
            runner_secs: 60,
            estimated_secs: 30,
            unpriced: 0,
        },
        obligations: ["access", "unrelated"]
            .into_iter()
            .map(|id| Obligation {
                id: id.into(),
                method: "example".into(),
                implementation: "service".into(),
                decision: "include".into(),
                selected: true,
                required: true,
                expected: "Return a document.".into(),
                ..Default::default()
            })
            .collect(),
        selected: vec!["access".into(), "unrelated".into()],
        required_obligations: vec!["access".into(), "unrelated".into()],
        gaps: vec![],
    };
    let case = json!({
        "schema_version":1, "id":"read","revision":1,"suite_id":"docs","title":"Read",
        "guarantee":"The owner can read.","basis":"Policy.","risk":"Access denied.",
        "obligation_ids":["access"],"actor":"Owner","operation":"read","method":"example",
        "implementation":"service","boundary":"API","setup":"Sign in.","cleanup":"Sign out.",
        "fixtures":{"record":"1"},"rules":{"ok":"1"},"variants":[{"id":"default"}],
        "failure_check":"status",
        "steps":[{"id":"fetch","action":"Read the record.","checks":[{"id":"status","observed":"HTTP",
            "comparison":"eq","expected":{"$rule":"ok"},"evidence":"Reply"}]}]
    });
    let suite = json!({
        "schema_version":1,"id":"docs","revision":1,"title":"Documents",
        "purpose":"Read","setup":"Create a record.","boundary":"API","case_ids":["read"]
    });
    let base = repo.commit(
        &plan.test_revision,
        "Designer",
        "Plan and draft",
        &[
            edit::document(SCOPE_PATH, &plan)?,
            edit::document("cases/read.json", &case)?,
            edit::document("suites/docs.json", &suite)?,
            edit::document(
                "fixtures/record.json",
                &json!({"id":"record","version":"1"}),
            )?,
            edit::document(
                "fixtures/rules/ok.json",
                &json!({"id":"ok","version":"1","expected":200}),
            )?,
        ],
    )?;
    Ok((temp, repo, base))
}

fn request(base: &str, revision: u32) -> Confirmation {
    serde_json::from_value(json!({
        "base":base,"case_id":"read","revision":revision,
        "links":[{"obligation_id":"access","variant_ids":["default"],"check_ids":["status"]}],
        "reason":"Review owner access"
    }))
    .unwrap()
}

#[test]
fn explicit_links_change_only_the_index_and_do_not_accept_or_follow_case_edits() -> Result<()> {
    let (_temp, repo, base) = setup()?;
    let read = |revision: &str| -> Result<Review> {
        let (scope, case) = Scope::for_case(&repo, revision, "read")?;
        Ok(scope.review(&repo, revision.to_owned(), case))
    };
    let draft = read(&base)?;
    assert!(!draft.verified);
    assert!(draft.links.is_empty());
    assert_eq!(draft.selected.len(), 1);
    assert!(draft.selected[0].required);
    assert_eq!(draft.selected[0].id, "access");
    let mut invalid = request(&base, 1);
    invalid.links[0].check_ids = vec!["missing".into()];
    assert!(invalid.save(&repo, "Reviewer").is_err());
    assert!(
        request(&base, 2)
            .save(&repo, "Reviewer")
            .unwrap_err()
            .is::<Stale>()
    );
    assert_eq!(repo.head()?, base);

    let review = request(&base, 1).save(&repo, "Reviewer")?;
    assert!(review.verified, "{}", review.reason);
    assert_eq!(repo.diff_paths(&base, &review.revision)?, [DESIGN_PATH]);
    assert_eq!(
        request(&base, 1).save(&repo, "Reviewer")?.revision,
        review.revision
    );
    let tree = Tree::load(&repo, None, Decisions::new())?;
    assert_eq!(tree.verified_obligations["read"], ["access"]);
    assert!(tree.link_issues.is_empty());
    assert!(tree.accepted.is_empty());

    let mut case = edit::read_case(&repo, &review.revision, "read")?;
    case.revision += 1;
    case.steps[0].action = "Read the archived record.".into();
    let changed = repo.commit(
        &review.revision,
        "Editor",
        "Change behavior",
        &[edit::document("cases/read.json", &case)?],
    )?;
    assert!(read(&review.revision)?.verified);
    let stale = read(&changed)?;
    assert!(!stale.verified);
    assert_eq!(stale.links, review.links);
    let tree = Tree::load(&repo, None, Decisions::new())?;
    assert!(tree.verified_obligations.is_empty());
    assert_eq!(tree.link_issues["read"], stale.reason);
    let updated = request(&changed, 2).save(&repo, "Reviewer")?;
    assert!(updated.verified);
    assert_eq!(updated.case_revision, 2);
    assert!(
        Tree::load(&repo, None, Decisions::new())?
            .accepted
            .is_empty()
    );
    Ok(())
}

#[test]
fn competing_edits_cannot_replace_or_rebind_a_reviewed_snapshot() -> Result<()> {
    let (_temp, repo, base) = setup()?;
    let case = edit::read_case(&repo, &base, "read")?;
    for path in design::paths(&case).chain([SCOPE_PATH.to_owned(), DESIGN_PATH.to_owned()]) {
        let change = Change::write(&path, "invalid");
        let previous = repo.read(&base, &path).ok();
        let changed = repo.commit(&repo.head()?, "Editor", "Concurrent change", &[change])?;
        let error = request(&base, 1).save(&repo, "Reviewer").unwrap_err();
        assert!(error.is::<Conflict>(), "{path}: {error:#}");
        assert!(request(&changed, 1).save(&repo, "Reviewer").is_err());
        assert_eq!(repo.head()?, changed);
        let restore = previous.map_or_else(|| Change::delete(&path), |b| Change::write(&path, b));
        repo.commit(&changed, "Editor", "Restore", &[restore])?;
    }
    repo.commit(
        &repo.head()?,
        "Editor",
        "Keep independent work",
        &[Change::write("tests/one.py", "# Test")],
    )?;
    assert!(request(&base, 1).save(&repo, "Reviewer")?.verified);
    assert_eq!(repo.read(&repo.head()?, "tests/one.py")?, b"# Test");
    Ok(())
}

#[test]
fn duplicate_claims_do_not_hide_other_verified_obligations() -> Result<()> {
    let (_temp, repo, base) = setup()?;
    let first = request(&base, 1).save(&repo, "Reviewer")?;
    let mut case = edit::read_case(&repo, &first.revision, "read")?;
    case.id = "also-read".into();
    case.obligation_ids.push("unrelated".into());
    let draft = edit::save(
        &repo,
        "Editor",
        &edit::Edit {
            base: first.revision,
            path: "cases/also-read.json".into(),
            value: serde_json::to_value(case)?,
            reason: "Add second case".into(),
        },
        edit::Actor::User,
    )?;
    // An unverified draft cannot displace the already confirmed link.
    let tree = Tree::load(&repo, None, Decisions::new())?;
    assert_eq!(tree.verified_obligations["read"], ["access"]);
    let mut second = request(&draft.revision, 1);
    second.case_id = "also-read".into();
    second.links.push(Link {
        obligation_id: "unrelated".into(),
        ..second.links[0].clone()
    });
    assert!(second.save(&repo, "Reviewer")?.verified);
    let tree = Tree::load(&repo, None, Decisions::new())?;
    assert!(!tree.verified_obligations.contains_key("read"));
    assert_eq!(tree.verified_obligations["also-read"], ["unrelated"]);
    assert_eq!(tree.link_issues["read"], tree.link_issues["also-read"]);
    assert!(tree.link_issues["read"].contains("access"));
    Ok(())
}
