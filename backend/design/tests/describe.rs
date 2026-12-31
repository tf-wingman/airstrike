//! End-to-end handoff tests. The live turn is opt-in and uses synthetic input.
use std::{fs, path::Path};

use airstrike_assessment::{ASSESSMENT_PATH, Assessment, Operation};
use airstrike_cases::{Case, Mode, Procedure, Suite};
use airstrike_codex::Client;
use airstrike_design::{DESIGN_PATH, describe};
use airstrike_harness::{Project, Stage};
use airstrike_planner::{Obligation, SCOPE_PATH, select};
use serde_json::Value;
use tokio::sync::mpsc;

fn stage(root: &Path, turns: usize) -> Stage {
    let tests = root.join("tests");
    let source = root.join("source");
    let neutral = root.join("worker");
    for p in [&tests, &source, &neutral] {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(
        source.join("labels.py"),
        r#"def normalize(labels):
    """Return distinct nonempty labels, trimmed and lowercased, in first-seen order."""
    return list(dict.fromkeys(label.strip().lower() for label in labels if label.strip()))

def save(labels, destination):
    """Save normalized labels one per line in UTF-8, without a final newline."""
    destination.write_text("\n".join(normalize(labels)), encoding="utf-8")

def load(destination):
    """Return saved labels in stored order."""
    return destination.read_text(encoding="utf-8").splitlines()
"#,
    )
    .unwrap();

    let mut operations = Vec::new();
    let mut scope = Vec::new();
    for (method, id, event, expected, evidence) in [
        (
            "property",
            "normalize",
            "Normalize a list of ASCII words with spaces.",
            "Normalize case and surrounding spaces, remove empty and duplicate labels, retain first-seen order.",
            "labels.py:2",
        ),
        (
            "workflow",
            "save",
            "Save labels to a fresh path, then reopen them.",
            "The exact UTF-8 file holds normalized labels separated by newlines with no final newline. Read them back in order.",
            "labels.py:6",
        ),
    ] {
        let op = Operation {
            id: id.into(),
            area: "Labels".into(),
            title: event.into(),
            actor: "Caller".into(),
            action: event.into(),
            expected: expected.into(),
            basis: "contract".into(),
            evidence: vec![evidence.into()],
            ..Default::default()
        };
        scope.push(Obligation {
            operation_id: id.into(),
            suite: "Manage labels".into(),
            actor: op.actor.clone(),
            variant: "mixed".into(),
            initial_state: "Isolated temporary directory".into(),
            event: event.into(),
            observation: "Read the returned labels independently".into(),
            expected: expected.into(),
            risk: "Ordering or normalization errors".into(),
            boundary: "Real Python library and temporary directory".into(),
            method: method.into(),
            implementation: "direct".into(),
            observations: vec!["return".into()],
            purpose: "merge".into(),
            evidence: op.evidence.clone(),
            decision: "include".into(),
            required: true,
            estimate_secs: Some(2),
            ..Default::default()
        });
        operations.push(op);
    }
    let plan = select("s1", "r2", 2, 20, scope, vec![]);
    let assessment = Assessment {
        schema_version: 1,
        source_revision: "s1".into(),
        operations,
        ..Default::default()
    };
    for (path, content) in [
        (SCOPE_PATH, serde_json::to_string(&plan).unwrap()),
        (ASSESSMENT_PATH, serde_json::to_string(&assessment).unwrap()),
    ] {
        let file = tests.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    let project = Project {
        name: "Label library".into(),
        source_revision: "s1".into(),
        test_revision: "r3".into(),
        parallel: 2,
        max_cases: 2,
        runner_secs: 20,
        timeout_secs: 60,
        ..Default::default()
    };
    let (events, mut updates) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(event) = updates.recv().await {
            if let airstrike_harness::Event::Progress { message, .. } = event {
                eprintln!("{message}");
            }
        }
    });
    Stage::new(
        "describe",
        project,
        Some(source),
        tests,
        "".into(),
        Value::Null,
        Client::new(neutral),
        turns,
        events,
    )
}

#[tokio::test]
async fn exhausted_budget_preserves_each_omitted_assignment() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = stage(temp.path(), 0);
    let out = tokio::spawn(async move { describe(&ctx).await })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out.files.len(), 1);
    assert!(out.files.contains_key(DESIGN_PATH));
    assert_eq!(out.gaps.len(), 2);
    assert!(
        out.gaps
            .iter()
            .all(|m| m.contains("obl_") && m.contains("limit reached"))
    );
}

#[tokio::test]
async fn failed_transport_stops_handoff_to_the_writer() {
    let temp = tempfile::tempdir().unwrap();
    let setup = stage(temp.path(), 1);
    let ctx = Stage::new(
        "describe",
        setup.project,
        setup.source,
        setup.tests,
        String::new(),
        Value::Null,
        Client::new(temp.path()).program(temp.path().join("missing-codex")),
        1,
        mpsc::unbounded_channel().0,
    );
    let error = describe(&ctx).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("All case design assignments failed")
    );
    assert_eq!(ctx.spent(), 1);
}

#[tokio::test]
async fn refuse_stale_plan_and_stopped_stage() {
    let temp = tempfile::tempdir().unwrap();
    let mut ctx = stage(temp.path(), 1);
    ctx.project.source_revision = "s2".into();
    assert!(describe(&ctx).await.is_err());
    ctx.project.source_revision = "s1".into();
    ctx.stop();
    assert!(describe(&ctx).await.is_err());
    assert_eq!(ctx.spent(), 0);
}

#[tokio::test]
#[ignore = "requires a local Codex app-server and up to three live turns"]
async fn live_describe_and_reuse() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = stage(temp.path(), 3);
    let out = describe(&ctx).await.unwrap();
    assert!(out.gaps.is_empty(), "{:?}", out.gaps);
    let cases: Vec<_> = out
        .files
        .iter()
        .filter(|(p, _)| p.starts_with("cases/"))
        .map(|(_, s)| Case::parse(s).unwrap())
        .collect();
    assert_eq!(cases.len(), 2);
    for case in &cases {
        case.validate(Mode::Accept).unwrap();
    }
    let mut suites = 0;
    for (path, content) in &out.files {
        if path.starts_with("suites/") {
            let suite: Suite = serde_json::from_str(content).unwrap();
            suite.validate_cases(&cases).unwrap();
            assert_eq!(suite.case_ids.len(), 2);
            suites += 1;
        }
        if path.starts_with("procedures/") {
            let procedure: Procedure = serde_json::from_str(content).unwrap();
            procedure.validate(&cases).unwrap();
        }
        let file = ctx.tests.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    assert_eq!(suites, 1);
    let before = ctx.spent();
    eprintln!(
        "{} live turns, {} case families, {} variants, {} procedures.",
        before,
        cases.len(),
        cases.iter().map(|c| c.variants.len()).sum::<usize>(),
        out.files
            .keys()
            .filter(|p| p.starts_with("procedures/"))
            .count()
    );
    let replay = describe(&ctx).await.unwrap();
    assert!(replay.gaps.is_empty() && replay.files.is_empty());
    assert_eq!(ctx.spent(), before);
}
