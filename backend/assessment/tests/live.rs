//! Explicit opt-in only. Use a neutral working directory and an artificial
//! target to verify the installed app-server without an existing workspace.
use airstrike_assessment::{ASSESSMENT_PATH, Assessment, understand};
use airstrike_codex::Client;
use airstrike_harness::{Project, Stage};
use serde_json::json;
use std::fs;
use tokio::sync::mpsc;

#[tokio::test]
#[ignore = "uses a live local Codex turn"]
async fn understand_a_product_without_its_tests() -> anyhow::Result<()> {
    let source = tempfile::tempdir()?;
    fs::write(
        source.path().join("README.md"),
        "A cart accepts up to four items. Adding a fifth must leave the count unchanged.",
    )?;
    fs::write(
        source.path().join("lib.rs"),
        "pub fn add(count: &mut usize) -> bool {\n if *count >= 4 {return false;}\n *count += 1; true\n}",
    )?;
    fs::write(
        source.path().join("test_heldout.py"),
        "def test_hidden(): assert 'never_show_this'",
    )?;
    let cwd = tempfile::tempdir()?;
    let tests = tempfile::tempdir()?;
    let ctx = Stage::new(
        "understand",
        Project {
            name: "Cart".into(),
            source_revision: "v1".into(),
            parallel: 1,
            ..Default::default()
        },
        Some(source.path().into()),
        tests.path().into(),
        String::new(),
        json!(null),
        Client::new(cwd.path()),
        1,
        mpsc::unbounded_channel().0,
    );
    let result = understand(&ctx).await?;
    let data = &result.files[ASSESSMENT_PATH];
    let assessment: Assessment = serde_json::from_str(data)?;
    assert!(!data.contains("never_show_this"));
    assert!(
        assessment
            .operations
            .iter()
            .any(|op| op.evidence.iter().any(|e| e.starts_with("lib.rs:"))),
        "{data}"
    );
    assert!(
        assessment
            .answers
            .iter()
            .any(|a| a.question_id == "Q1" && a.status == "supported"),
        "{data}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "uses a live local Codex turn"]
async fn inspect_upstream_test_evidence_independently() -> anyhow::Result<()> {
    use airstrike_assessment::{EXISTING_PATH, Existing, inspect};
    let source = tempfile::tempdir()?;
    fs::write(
        source.path().join("test_cart.py"),
        "from cart import add\n\ndef test_full():\n    count = 4\n    assert add(count) == 4\n",
    )?;
    let cwd = tempfile::tempdir()?;
    let tests = tempfile::tempdir()?;
    let ctx = Stage::new(
        "inspect",
        Project {
            name: "Cart".into(),
            source_revision: "v1".into(),
            parallel: 1,
            inspect_tests: true,
            ..Default::default()
        },
        Some(source.path().into()),
        tests.path().into(),
        String::new(),
        json!(null),
        Client::new(cwd.path()),
        1,
        mpsc::unbounded_channel().0,
    );
    let result = inspect(&ctx).await?;
    let data = &result.files[EXISTING_PATH];
    let existing: Existing = serde_json::from_str(data)?;
    assert_eq!(ctx.spent(), 1);
    assert!(
        existing
            .suites
            .iter()
            .flat_map(|s| &s.checks)
            .any(|c| c.contains("test_cart.py:")),
        "{data}"
    );
    Ok(())
}
