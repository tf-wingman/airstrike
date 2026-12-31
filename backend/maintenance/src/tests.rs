use super::*;
use airstrike_codex::Client;
use airstrike_harness::Project;
use serde_json::Value;
use std::fs;
use tempfile::{TempDir, tempdir};
use tokio::sync::mpsc;

fn assignment(turns: usize) -> (Stage, TempDir) {
    let dir = tempdir().unwrap();
    let tests = dir.path().join("tests");
    fs::create_dir_all(tests.join("cases")).unwrap();
    fs::write(tests.join("cases/publish.json"),json!({
        "schema_version":1,"id":"publish","revision":1,"title":"Publish a document","suite_id":"docs",
        "guarantee":"A published document appears on a new read.",
        "steps":[{"id":"read","action":"Read the published document.","checks":[{"id":"persisted","observed":"Publication state","comparison":"eq","evidence":"Fresh read","expected":true}]}],
        "variants":[{"id":"viewer"}]}).to_string()).unwrap();
    let evidence = json!({"design_digests":{"publish":"original"},
        "current":{"id":"run-example","test_revision":"T","source_revision":"S","selection":{"purpose":"pr"},
        "design_digests":{"publish":"original"},
        "result":{"results":[{"case_id":"publish","revision":1,"variant_id":"viewer","target":"app","build":"1",
           "outcome":"failed","attempts":[{"attempt":1,"native_attempt":1,"outcome":"failed","checks":[{"check_id":"persisted","outcome":"failed"}]}]}]}}});
    let project = Project {
        name: "Document sample".into(),
        source_revision: "S".into(),
        test_revision: "T".into(),
        ..Default::default()
    };
    let cwd = dir.path().join("scratch");
    fs::create_dir(&cwd).unwrap();
    let ctx = Stage::new(
        "maintain",
        project,
        None,
        tests,
        String::new(),
        evidence,
        Client::new(cwd),
        turns,
        mpsc::unbounded_channel().0,
    );
    (ctx, dir)
}

#[tokio::test]
async fn budget_shortfall_keeps_issue_references_outside_git() {
    let (ctx, _dir) = assignment(0);
    let output = maintain(&ctx).await.unwrap();
    assert_eq!(ctx.spent(), 0);
    assert!(output.gaps.iter().any(|g| g.contains("budget")));
    assert!(
        output
            .gaps
            .iter()
            .any(|g| g.contains("run-example") && g.contains("Insufficient evidence"))
    );
    assert_eq!(output.files.len(), 1);
    let record = &output.files[MAINTENANCE_PATH];
    assert!(
        record.contains("publish") && !record.contains("run-example") && !record.contains("failed")
    );
    assert!(!ctx.tests.join(MAINTENANCE_PATH).exists());
}

#[tokio::test]
async fn a_review_only_commit_keeps_both_revisions_without_a_test_change_warning() -> Result<()> {
    let (mut ctx, _dir) = assignment(0);
    ctx.project.test_revision = "T2".into();
    let warns = |output: &Output| {
        output
            .gaps
            .iter()
            .any(|g| g.contains("another test snapshot"))
    };
    assert!(warns(&maintain(&ctx).await?));
    ctx.evidence["review_only_change"] = json!(true);
    let output = maintain(&ctx).await?;
    assert!(!warns(&output));
    assert!(output.files[MAINTENANCE_PATH].contains("publish"));
    assert_eq!(ctx.evidence["current"]["test_revision"], "T");
    assert_eq!(ctx.project.test_revision, "T2");
    Ok(())
}

#[tokio::test]
async fn changed_design_keeps_the_failure_out_of_diagnosis_and_proposals() -> Result<()> {
    let (mut ctx, _dir) = assignment(1);
    ctx.project.test_revision = "T2".into();
    ctx.evidence["design_digests"]["publish"] = json!("changed-suite-setup");
    let output = maintain(&ctx).await?;
    assert!(output.files.is_empty());
    assert_eq!(ctx.spent(), 0);
    assert!(output.gaps.iter().any(|gap| {
        gap.contains("Historical evidence")
            && gap.contains("run-example")
            && gap.contains("first failure at attempt 1")
    }));
    Ok(())
}

#[tokio::test]
async fn only_legacy_runs_can_fall_back_to_the_exact_valid_test_snapshot() -> Result<()> {
    let (mut ctx, _dir) = assignment(0);
    ctx.evidence["current"]["design_digests"] = json!({});
    assert!(maintain(&ctx).await?.files.is_empty());
    ctx.evidence["current"]
        .as_object_mut()
        .unwrap()
        .remove("design_digests");
    assert!(maintain(&ctx).await?.files[MAINTENANCE_PATH].contains("publish"));
    ctx.evidence["design_digests"] = json!({});
    assert!(maintain(&ctx).await?.files.is_empty());
    ctx.evidence["design_digests"] = json!({"publish":"original"});
    ctx.project.test_revision = "T2".into();
    ctx.evidence["review_only_change"] = json!(true);
    assert!(maintain(&ctx).await?.files.is_empty());
    Ok(())
}

#[tokio::test]
async fn clean_review_supersedes_prior_proposals_only_once() -> Result<()> {
    let (mut ctx, _dir) = assignment(0);
    let prior = maintain(&ctx).await?;
    assert!(prior.files[MAINTENANCE_PATH].contains("publish"));

    ctx.project.test_revision = "T2".into();
    let run = &mut ctx.evidence["current"];
    run["test_revision"] = json!("T2");
    run["id"] = json!("clean-run");
    let row = &mut run["result"]["results"][0];
    row["outcome"] = json!("passed");
    row["attempts"][0]["outcome"] = json!("passed");
    row["attempts"][0]["checks"][0]["outcome"] = json!("passed");
    assert!(maintain(&ctx).await?.files.is_empty());

    let path = ctx.tests.join(MAINTENANCE_PATH);
    fs::create_dir(ctx.tests.join("analysis"))?;
    fs::write(&path, &prior.files[MAINTENANCE_PATH])?;
    let clean = maintain(&ctx).await?;
    let record = &clean.files[MAINTENANCE_PATH];
    assert_eq!(
        serde_json::from_str::<Value>(record)?,
        json!({"schema_version":1,"source_revision":"S","test_revision":"T2","proposals":[],"gaps":[]})
    );
    assert_eq!(fs::read_to_string(&path)?, prior.files[MAINTENANCE_PATH]);
    fs::write(path, record)?;
    assert!(maintain(&ctx).await?.files.is_empty());
    Ok(())
}

#[tokio::test]
async fn incomplete_inputs_leave_review_gaps_without_losing_other_work() {
    let (mut ctx, _dir) = assignment(1);
    fs::write(ctx.tests.join("cases/invalid.json"), b"{}").unwrap();
    ctx.evidence["current"]["result"]["results"][0]["build"] = json!("x".repeat(MAX_BATCH_BYTES));
    let output = maintain(&ctx).await.unwrap();
    assert!(output.gaps.iter().any(|g| g.contains("invalid.json")));
    assert!(output.gaps.iter().any(|g| g.contains("complete record")));
    assert!(output.files[MAINTENANCE_PATH].contains("publish"));
    assert_eq!(ctx.spent(), 0);
}

#[tokio::test]
async fn journey_failure_is_reviewed_only_at_its_pinned_procedure_and_sources() {
    let (mut ctx, _dir) = assignment(0);
    let mut family: Value = ctx.json("cases/publish.json").unwrap();
    family["actor"] = json!("Viewer");
    family["operation"] = json!("Read");
    family["implementation"] = json!("service");
    family["obligation_ids"] = json!(["source-obligation"]);
    let path = ctx.tests.join("cases/publish.json");
    fs::write(&path, family.to_string()).unwrap();
    let procedure = json!({
        "schema_version":1,"id":"refresh","revision":4,"title":"Read twice",
        "interface":"API","outcome":"Both reads show the published state.",
        "setup":"Publish once.","cleanup":"Remove the document.",
        "steps":[
            {"case_id":"publish","revision":1,"variant_id":"viewer","step_id":"read","before":"published","after":"read"},
            {"case_id":"publish","revision":1,"variant_id":"viewer","step_id":"read","before":"read","after":"reread"}
        ]
    });
    fs::create_dir(ctx.tests.join("procedures")).unwrap();
    fs::write(
        ctx.tests.join("procedures/refresh.json"),
        procedure.to_string(),
    )
    .unwrap();
    ctx.evidence["design_digests"]["journey.refresh"] = json!("pinned-sources");
    ctx.evidence["current"]["design_digests"]["journey.refresh"] = json!("pinned-sources");
    let row = &mut ctx.evidence["current"]["result"]["results"][0];
    row["case_id"] = json!("journey.refresh");
    row["revision"] = json!(4);
    row["variant_id"] = json!("default");
    row["attempts"][0]["checks"][0]["check_id"] = json!("2.persisted");
    let output = maintain(&ctx).await.unwrap();
    let review: Review = serde_json::from_str(&output.files[MAINTENANCE_PATH]).unwrap();
    assert_eq!(review.proposals.len(), 1);
    let proposal = review.proposals.first().unwrap();
    assert_eq!(proposal.case_id, "journey.refresh");
    assert_eq!(proposal.revision, 4);
    assert_eq!(proposal.variant_id, "default");
    assert_eq!(proposal.check_ids, ["2.persisted".to_string()].into());
    assert!(proposal.obligation_ids.is_empty());
    assert!(proposal.scope.contains("numbered procedure steps"));
    assert!(!output.gaps.iter().any(|gap| gap.contains("Load the exact")));

    family["revision"] = json!(2);
    fs::write(&path, family.to_string()).unwrap();
    let stale = maintain(&ctx).await.unwrap();
    assert!(stale.files.is_empty());
    assert!(stale.gaps.iter().any(|gap| gap.contains("exact procedure")));
    assert!(
        stale
            .gaps
            .iter()
            .any(|gap| gap.contains("refresh.json") && gap.contains("revision 1"))
    );
    assert_eq!(ctx.spent(), 0);
}

#[tokio::test]
async fn stale_case_and_cancellation_never_publish_a_proposal() {
    let (mut ctx, _dir) = assignment(1);
    ctx.evidence["current"]["result"]["results"][0]["revision"] = json!(2);
    let output = maintain(&ctx).await.unwrap();
    assert!(output.files.is_empty());
    assert!(output.gaps.iter().any(|g| g.contains("exact case")));
    ctx.evidence = Value::Null;
    assert!(maintain(&ctx).await.unwrap().files.is_empty());
    ctx.stop();
    assert!(maintain(&ctx).await.is_err());
    assert_eq!(ctx.spent(), 0);
}

#[tokio::test]
#[ignore = "Uses one live turn with the user-managed Codex daemon"]
async fn live_synthetic_diagnosis() {
    let (ctx, _dir) = assignment(1);
    let output = maintain(&ctx).await.unwrap();
    assert_eq!(ctx.spent(), 1);
    assert!(
        !output
            .gaps
            .iter()
            .any(|g| g.contains("could not be interpreted")),
        "{:?}",
        output.gaps
    );
    assert!(output.gaps.iter().any(|g| g.contains("Interpretation")));
    assert_eq!(output.files.len(), 1);
    let record = &output.files[MAINTENANCE_PATH];
    assert!(record.contains("persisted") && !record.contains("run-example"));
}
