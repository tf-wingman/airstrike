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
    let evidence = json!({"current":{"id":"run-example","test_revision":"T","source_revision":"S","selection":{"purpose":"pr"},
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
