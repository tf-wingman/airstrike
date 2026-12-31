//! Run with cargo test -p airstrike-executor --test native -- --ignored.
//! These are disposable fixtures. No product checkout or database is required.
#![cfg(target_os = "linux")]

use airstrike_executor::{
    Campaign, Control, Outcome::*, RunResult, Start, Target, Workspace, execute, read_checkpoint,
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio::sync::{mpsc, watch};

fn workspace() -> (tempfile::TempDir, Workspace, Campaign) {
    let root = tempfile::tempdir().unwrap();
    let tests = root.path().join("tests");
    let output = root.path().join("output");
    fs::create_dir(&tests).unwrap();
    fs::create_dir(&output).unwrap();
    let mut target = Target::local("app-1");
    target.resources.push("shared".into());
    let campaign = serde_json::from_value(json!({
        "run_id":"campaign","test_revision":"tests-1","source_revision":"app-1",
        "cases":[],"bindings":[],"profiles":[],"selected":[],"targets":[target],
        "limits":{"timeout_secs":60,"runner_secs":90,"parallel":2}
    }))
    .unwrap();
    (root, Workspace::new(tests, None, output), campaign)
}

fn add(c: &mut Campaign, name: &str, native: &str, mut profile: Value) {
    profile["id"] = json!(name);
    profile["schema_version"] = json!(1);
    c.profiles.push(serde_json::from_value(profile).unwrap());
    c.selected
        .push(serde_json::from_value(json!({"case_id":name,"variant_id":"default"})).unwrap());
    c.cases.push(
        serde_json::from_value(json!({
            "schema_version":1,"id":name,"revision":1,"title":name,"suite_id":"devices",
            "variants":[{"id":"default"}],"steps":[{"id":"read","checks":[
                {"id":"value","comparison":"eq","expected":42}
            ]}]
        }))
        .unwrap(),
    );
    c.bindings.push(
        serde_json::from_value(json!({"case_id":name,"revision":1,"variant_id":"default",
        "profile_id":name,"native_id":native,"check_ids":["value"]}))
        .unwrap(),
    );
}

fn file(dir: &Path, name: &str, data: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

async fn run(c: &Campaign, ws: &Workspace, start: Start) -> (RunResult, usize) {
    let (_control, rx) = watch::channel(Control::Run);
    let (tx, mut progress) = mpsc::unbounded_channel();
    let result = execute(c.clone(), ws.clone(), start, rx, tx).await.unwrap();
    let mut parallel = 0;
    while let Some(p) = progress.recv().await {
        parallel = parallel.max(p.active.len());
        assert!(p.active.len() <= c.limits.parallel);
        assert!(p.completed <= p.total);
    }
    assert_eq!(read_checkpoint(c, ws).unwrap(), result);
    let replay =
        airstrike_executor::reinterpret(c, &result, |path| Ok(fs::read(ws.output.join(path))?))
            .unwrap();
    assert_eq!(replay, result);
    (result, parallel)
}

const PYTHON: &str = r#"
from pathlib import Path
import json, os, time
shared = Path(os.environ["AIRSTRIKE_RESOURCE"]) / "shared"

def event(request, value):
    with open(os.environ["AIRSTRIKE_EVENTS"], "a") as stream:
        print(json.dumps(dict(native_id=request.node.nodeid, step_id="read",
            check_id="value", actual=value, outcome="passed" if value == 42 else "failed")), file=stream)

def test_create(request):
    (shared / "value").write_text("42")
    event(request, 42)

def test_read(request):
    event(request, int((shared / "value").read_text()))

def test_bad(request):
    event(request, 43)
    assert 43 == 42

def test_wait(request):
    event(request, 43)
    (shared / "ready").touch()
    time.sleep(30)

def test_outside():
    raise AssertionError("not selected")
"#;

#[tokio::test]
#[ignore = "needs the Linux worker with pytest, Cargo and Playwright Test"]
async fn one_campaign_crosses_runners_and_releases_a_shared_fixture() {
    let (_root, ws, mut c) = workspace();
    file(&ws.tests, "test_api.py", PYTHON);
    add(
        &mut c,
        "prepare",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    add(
        &mut c,
        "consumer",
        "test_api.py::test_read",
        json!({"runner":"pytest","resources":["shared"],"depends_on":["prepare"]}),
    );
    file(
        &ws.tests,
        "lib/Cargo.toml",
        "[package]\nname='example'\nversion='1.0.0'\nedition='2024'\n",
    );
    file(
        &ws.tests,
        "lib/src/lib.rs",
        r##"
#[test] fn read() {
    let event=r#"{"native_id":"read","step_id":"read","check_id":"value","actual":42,"outcome":"passed"}"#;
    std::fs::write(std::env::var("AIRSTRIKE_EVENTS").unwrap(),event).unwrap();
}
#[test] fn read_other() {panic!("not selected");}
"##,
    );
    add(
        &mut c,
        "unit",
        "read",
        json!({"runner":"cargo","args":["--manifest-path","lib/Cargo.toml"]}),
    );
    file(
        &ws.tests,
        "ui/playwright.config.js",
        "module.exports={testDir:'.',projects:[{name:'browser'}]};",
    );
    file(
        &ws.tests,
        "ui/api.spec.js",
        r#"
const {test} = require('@playwright/test');
test('view', async () => {
    require('fs').appendFileSync(process.env.AIRSTRIKE_EVENTS,JSON.stringify({
        native_id:'[browser] › api.spec.js › view',step_id:'read',check_id:'value',actual:42,outcome:'passed'
    }));
});
test('outside',async()=>{throw Error('not selected')});
"#,
    );
    add(
        &mut c,
        "browser",
        "[browser] › api.spec.js › view",
        json!({"runner":"playwright","args":["--config","ui/playwright.config.js"]}),
    );
    let (result, parallel) = run(&c, &ws, Start::New).await;
    assert_eq!(parallel, 2);
    assert_eq!(result.state, "completed");
    assert_eq!(result.collected, 4, "{result:#?}");
    assert!(result.discovered > result.collected);
    assert!(result.issues.is_empty(), "{:?}", result.issues);
    assert!(result.unknown.is_empty());
    for row in &result.results {
        assert_eq!(row.outcome, Passed, "{row:#?}");
        let attempt = &row.attempts[0];
        assert!(attempt.started);
        assert_eq!(attempt.checks[0].actual, Some(json!(42)));
        assert!(
            attempt
                .evidence
                .iter()
                .all(|path| ws.output.join(path).is_file())
        );
        if matches!(row.case_id.as_str(), "prepare" | "consumer") {
            assert_eq!(attempt.cleanup, Some(Passed));
        }
    }
    assert!(!ws.output.join(".executor/resource-shared").exists());
}

#[tokio::test]
#[ignore = "needs the Linux worker with Playwright Test and system Chromium"]
async fn screenshot_belongs_to_one_failed_native_attempt_across_replay() {
    let (_root, ws, mut c) = workspace();
    file(
        &ws.tests,
        "ui/playwright.config.js",
        "module.exports={testDir:'.',projects:[{name:'browser'}]};",
    );
    file(
        &ws.tests,
        "ui/page.spec.js",
        r#"
const { test, expect } = require('@playwright/test');
const fs = require('fs');
test.use({launchOptions:{executablePath:'/usr/bin/chromium'}});
function record(name, info, value) {
    fs.appendFileSync(process.env.AIRSTRIKE_EVENTS, JSON.stringify({
        native_id:'[browser] › page.spec.js › ' + name, attempt:info.retry+1,
        step_id:'read', check_id:'value', actual:value, outcome:value===42?'passed':'failed'
    }) + '\n');
}
test('retry', async ({page}, info) => {
    const value = info.retry ? 42 : 43;
    record('retry', info, value);
    if (!info.retry) {
        await page.setContent('<h1>Synthetic mismatch</h1>');
        const png = await page.screenshot();
        // The failure owns row 2, attempt 1. No other slot can claim it.
        for (const slot of ['2-1', '2-2', '1-1']) {
            fs.writeFileSync(process.env.AIRSTRIKE_OUTPUT+'/screenshot-'+slot+'.png', png);
        }
        await info.attach('example', {body:'synthetic note', contentType:'text/plain'});
    }
    expect(value).toBe(42);
});
test('pass', async ({}, info) => {record('pass', info, 42)});
"#,
    );
    add(
        &mut c,
        "pass",
        "[browser] › page.spec.js › pass",
        json!({"runner":"playwright","args":["--config","ui/playwright.config.js"],
               "env":{"TEST_CAPTURE_SCREENSHOTS":"1"},"retries":1}),
    );
    add(
        &mut c,
        "retry",
        "[browser] › page.spec.js › retry",
        json!({"runner":"playwright"}),
    );
    c.bindings[1].profile_id = "pass".into();
    c.profiles.pop();
    let (result, _) = run(&c, &ws, Start::New).await;
    let failed = &result.results[1].attempts;
    assert_eq!(failed.len(), 2, "{result:#?}");
    assert_eq!(failed[0].outcome, Failed);
    assert_eq!(failed[1].outcome, Passed);
    let png = "invocation-2/screenshot-2-1.png";
    assert!(failed[0].evidence.iter().any(|path| path == png));
    assert_eq!(result.results[0].attempts[0].evidence, failed[1].evidence);
    assert!(
        failed[1]
            .evidence
            .iter()
            .all(|path| !path.ends_with(".png"))
    );
    assert!(
        fs::read(ws.output.join(png))
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    assert!(!ws.output.join("invocation-2/screenshot-2-2.png").exists());
    assert!(!ws.output.join("invocation-2/screenshot-1-1.png").exists());
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.contains("unavailable") && issue.contains("example"))
    );
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("iVBORw0KGgo")
    );
    let mut moved = result.clone();
    moved.results[0].attempts[0].evidence.push(png.into());
    assert!(
        airstrike_executor::reinterpret(&c, &moved, |path| Ok(fs::read(ws.output.join(path))?))
            .is_err()
    );
    assert!(
        airstrike_executor::reinterpret(&c, &result, |path| {
            if path == png {
                return Ok(b"invalid".to_vec());
            }
            Ok(fs::read(ws.output.join(path))?)
        })
        .is_err()
    );
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn serial_profiles_checkpoint_the_previous_result_with_the_next_dispatch() {
    let (_root, ws, mut c) = workspace();
    c.limits.parallel = 1;
    file(&ws.tests, "test_api.py", PYTHON);
    add(
        &mut c,
        "prepare",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    add(
        &mut c,
        "consumer",
        "test_api.py::test_read",
        json!({"runner":"pytest","resources":["shared"],"depends_on":["prepare"]}),
    );
    let (_control, rx) = watch::channel(Control::Run);
    let (tx, mut progress) = mpsc::unbounded_channel();
    let result = execute(c.clone(), ws.clone(), Start::New, rx, tx)
        .await
        .unwrap();
    let mut checkpoints = vec![];
    while let Some(p) = progress.recv().await {
        checkpoints.push((p.completed, p.active.len()));
    }
    // Collection, execution and one terminal checkpoint. The first result
    // is durable when its consumer is dispatched, with no idle rewrites.
    assert_eq!(checkpoints, [(0, 1), (0, 1), (1, 1), (1, 1), (2, 0)]);
    assert!(result.results.iter().all(|r| r.outcome == Passed));
    assert_eq!(read_checkpoint(&c, &ws).unwrap(), result);
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn user_retry_keeps_first_failure_and_does_not_repeat_passing_work() {
    let (_root, ws, mut c) = workspace();
    file(&ws.tests, "test_api.py", PYTHON);
    add(
        &mut c,
        "fail",
        "test_api.py::test_bad",
        json!({"runner":"pytest"}),
    );
    add(
        &mut c,
        "pass",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    add(
        &mut c,
        "dependent",
        "test_api.py::test_read",
        json!({"runner":"pytest","depends_on":["fail"]}),
    );
    let (first, _) = run(&c, &ws, Start::New).await;
    let (second, _) = run(&c, &ws, Start::Retry).await;
    assert_eq!(second.results[0].outcome, Blocked);
    assert_eq!(second.results[1].outcome, Failed);
    assert_eq!(second.results[2].outcome, Passed);
    assert_eq!(second.results[2], first.results[2]);
    let attempts = &second.results[1].attempts;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0], first.results[1].attempts[0]);
    assert_ne!(attempts[0].evidence, attempts[1].evidence);
    assert_eq!(attempts[1].attempt, 2);
    assert_eq!(second.collected, 2);
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn retry_mixed_checks_keeps_the_review_on_its_successful_native_attempt() {
    let (_root, ws, mut c) = workspace();
    file(&ws.tests, "test_api.py", PYTHON);
    add(
        &mut c,
        "fail",
        "test_api.py::test_bad",
        json!({"runner":"pytest"}),
    );
    add(
        &mut c,
        "review",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    for case in &mut c.cases {
        let checks = &mut case.steps[0].checks;
        let mut visual = checks[0].clone();
        visual.id = "displayed".into();
        visual.manual_by = "operator".into();
        checks.push(visual);
    }
    let (first, _) = run(&c, &ws, Start::New).await;
    assert_eq!(first.results[0].outcome, Failed);
    let review = &first.results[1];
    assert_eq!(review.outcome, Unverified);
    assert_eq!(review.attempts[0].native_outcome, Some(Passed));
    assert_eq!(c.read_retry_checkpoint(&ws).unwrap(), (first.clone(), true));
    let (second, _) = run(&c, &ws, Start::Retry).await;
    assert_eq!(second.results[1], *review);
    let attempts = &second.results[0].attempts;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0], first.results[0].attempts[0]);
    assert!(attempts.iter().all(|a| a.checks[1].manual.is_none()));
    assert_eq!(attempts[1].outcome, Failed);
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn retry_recreates_the_released_shared_fixture() {
    let (_root, ws, mut c) = workspace();
    let consumer = r#"
def test_after_setup(request):
    value = int((shared / "value").read_text()) + 1
    event(request, value)
    assert value == 42
"#;
    file(&ws.tests, "test_api.py", &format!("{PYTHON}{consumer}"));
    add(
        &mut c,
        "prepare",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    add(
        &mut c,
        "consumer",
        "test_api.py::test_after_setup",
        json!({"runner":"pytest","resources":["shared"],"depends_on":["prepare"]}),
    );
    let (first, _) = run(&c, &ws, Start::New).await;
    assert!(!ws.output.join(".executor/resource-shared").exists());
    let (second, _) = run(&c, &ws, Start::Retry).await;
    assert!(!ws.output.join(".executor/resource-shared").exists());
    assert_eq!(second.results[0].outcome, Failed);
    assert_eq!(second.results[1].outcome, Passed);
    for (i, expected) in [43, 42].into_iter().enumerate() {
        let attempts = &second.results[i].attempts;
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0], first.results[i].attempts[0]);
        assert_eq!(attempts[1].checks[0].actual, Some(json!(expected)));
        assert_eq!(attempts[1].cleanup, Some(Passed));
    }
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn pause_after_collection_then_stop_a_running_process_without_losing_a_failure() {
    let (_root, ws, mut c) = workspace();
    file(
        &ws.tests,
        "test_api.py",
        &format!("{PYTHON}\ntime.sleep(0.3)\n"),
    );
    add(
        &mut c,
        "slow",
        "test_api.py::test_wait",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    let (control, rx) = watch::channel(Control::Run);
    let (tx, mut progress) = mpsc::unbounded_channel();
    let task = tokio::spawn(execute(c, ws.clone(), Start::New, rx, tx));
    tokio::time::timeout(Duration::from_secs(10), async {
        while progress.recv().await.unwrap().active.is_empty() {}
        control.send(Control::Pause).unwrap();
        loop {
            let p = progress.recv().await.unwrap();
            if p.state == "paused" && p.active.is_empty() {
                break;
            }
        }
        assert!(ws.output.join("invocation-1/process.json").is_file());
        assert!(!ws.output.join("invocation-2").exists());
        control.send(Control::Run).unwrap();
        while !ws.output.join(".executor/resource-shared/ready").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        control.send(Control::Stop).unwrap();
        let result = task.await.unwrap().unwrap();
        assert_eq!(result.state, "stopped");
        assert_eq!(result.results[0].outcome, Failed, "{result:#?}");
        assert_eq!(
            result.results[0].attempts[0].checks[0].actual,
            Some(json!(43))
        );
        assert!(!ws.output.join(".executor/resource-shared").exists());
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn session_cleanup_failure_blocks_dependents_even_after_junit_reports_a_pass() {
    let (_root, ws, mut c) = workspace();
    file(&ws.tests, "test_api.py", PYTHON);
    file(
        &ws.tests,
        "conftest.py",
        r#"
import pytest
@pytest.hookimpl(hookwrapper=True, tryfirst=True)
def pytest_sessionfinish(session, exitstatus):
    yield
    if not session.config.option.collectonly:
        raise RuntimeError("session cleanup failed")
"#,
    );
    add(
        &mut c,
        "prepare",
        "test_api.py::test_create",
        json!({"runner":"pytest","resources":["shared"]}),
    );
    add(
        &mut c,
        "reader",
        "test_api.py::test_read",
        json!({"runner":"pytest","resources":["shared"],"depends_on":["prepare"]}),
    );
    let (result, _) = run(&c, &ws, Start::New).await;
    let attempt = &result.results[0].attempts[0];
    assert_eq!(attempt.native_outcome, Some(Passed));
    assert_eq!(attempt.checks[0].outcome, Passed);
    assert_eq!(attempt.cleanup, Some(Incomplete));
    assert_eq!(result.results[0].outcome, Incomplete);
    assert_eq!(result.results[1].outcome, Blocked);
    assert!(result.results[1].attempts.is_empty());
    assert!(!ws.output.join("invocation-3").exists());
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.contains("Session cleanup is unverified"))
    );
    assert!(!ws.output.join(".executor/resource-shared").exists());
}

#[tokio::test]
#[ignore = "needs the Linux worker with pytest"]
async fn a_timeout_distinguishes_a_started_test_from_an_unobserved_test() {
    let (_root, ws, mut c) = workspace();
    file(
        &ws.tests,
        "test_timer.py",
        r#"
import json, os, time
def test_first(request):
    with open(os.environ["AIRSTRIKE_EVENTS"], "a") as log:
        print(json.dumps(dict(native_id=request.node.nodeid, started=True)), file=log)
    time.sleep(30)
def test_second():
    raise AssertionError("execution continued past the deadline")
"#,
    );
    add(
        &mut c,
        "first",
        "test_timer.py::test_first",
        json!({"runner":"pytest","timeout_secs":2}),
    );
    add(
        &mut c,
        "second",
        "test_timer.py::test_second",
        json!({"runner":"pytest"}),
    );
    c.bindings[1].profile_id = "first".into();
    c.profiles.pop();
    let (result, _) = run(&c, &ws, Start::New).await;
    let first = &result.results[0].attempts[0];
    let second = &result.results[1].attempts[0];
    assert_eq!(first.outcome, Incomplete);
    assert!(first.started);
    assert_eq!(second.outcome, Unverified);
    assert!(!second.started);
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.contains("timed out"))
    );
    assert_eq!(first.evidence, second.evidence);
    assert!(!ws.output.join("invocation-3").exists());
}
