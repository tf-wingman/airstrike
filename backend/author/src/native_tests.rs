//! Opt in on Linux with cargo test -p airstrike-author -- --ignored.
//! Exercise only fixed development fixtures through the worker sandbox.
use airstrike_runner::{Binding, Invocation, Outcome, RunProfile};
use airstrike_sandbox as sandbox;
use serde_json::json;
use std::{fs, path::Path, time::Duration};
use tokio::sync::watch;

use super::{Assignment, assignment::tests::sample, proposal::tests::proposal, render::render};

async fn invoke(
    root: &Path,
    cmd: Invocation,
    screenshots: Vec<String>,
) -> (sandbox::Outcome, Vec<String>) {
    let mut request = sandbox::Invocation::new(
        root.to_owned(),
        None,
        cmd.program,
        cmd.args,
        Duration::from_secs(60),
    );
    request.outputs = cmd
        .report
        .into_iter()
        .chain(cmd.events)
        .chain(screenshots)
        .collect();
    request.env = cmd.env;
    request.inputs = cmd.files;
    let (_tx, rx) = watch::channel(false);
    let mut output = sandbox::run(&request, rx).await.unwrap();
    let mut images = vec![];
    output.files.retain(|path, data| {
        if !sandbox::is_screenshot(path) {
            return true;
        }
        assert!(sandbox::decode_screenshot(data, request.max_bytes).is_ok());
        images.push(path.clone());
        false
    });
    // Never include an image in an assertion diagnostic.
    for text in [&output.stdout, &output.stderr]
        .into_iter()
        .chain(output.files.values())
    {
        assert!(!text.contains("iVBORw0KGgo"));
    }
    assert!(
        output.issues.is_empty() && !output.truncated && output.cleanup_error.is_none(),
        "{output:?}"
    );
    (output, images)
}

async fn exercise(runner: &str, code: &str) {
    let mut input = proposal();
    input["runner"] = json!(runner);
    input["code"] = json!(code);
    for id in ["named", "blocked"] {
        input["rows"]
            .as_array_mut()
            .unwrap()
            .push(json!({"variant_id":id,"check_ids":["title"],"targets":["local"]}));
    }
    let mut case = sample();
    let mut blocked = case.variants[1].clone();
    blocked.id = "blocked".into();
    case.variants.push(blocked);
    let job = Assignment::prepare(case, &[], |_| unreachable!()).unwrap();
    let output = render(&job, &serde_json::from_value(input).unwrap(), &["local"]).unwrap();
    let profile: RunProfile = serde_json::from_str(
        output
            .files
            .iter()
            .find(|(path, _)| path.starts_with("profiles/"))
            .unwrap()
            .1,
    )
    .unwrap();
    let bindings: Vec<Binding> =
        serde_json::from_str(&output.files[&format!("bindings/{}.json", profile.id)]).unwrap();
    let temp = tempfile::tempdir().unwrap();
    for (name, value) in output.files {
        let path = temp.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }
    let selection: Vec<_> = bindings.iter().map(|b| b.native_id.clone()).collect();
    let (list, _) = invoke(temp.path(), profile.collection().unwrap(), vec![]).await;
    assert_eq!(list.code, Some(0), "{list:?}");
    let discovered = profile.discover(&list.stdout).unwrap();
    assert_eq!(discovered.len(), 3);
    assert!(
        selection.iter().all(|id| discovered.contains(id)),
        "{discovered:?} != {selection:?}"
    );
    let (run, images) = invoke(
        temp.path(),
        profile.execution(&selection).unwrap(),
        profile.screenshots(&selection),
    )
    .await;
    assert!(images.is_empty());
    // An intentional mismatch must survive the failure.
    assert_ne!(run.code, Some(0), "{run:?}");
    let parsed = profile.parse(
        &selection,
        &run.stdout,
        run.files.get("junit.xml").map(String::as_str),
        run.files.get("events.jsonl").map(String::as_str),
    );
    assert!(
        parsed.issues.is_empty() && parsed.unknown.is_empty(),
        "{parsed:?} {run:?}"
    );
    assert_eq!(parsed.attempts.len(), 3, "{run:?}");
    if runner == "playwright" {
        // A user may request failure images. Selection order can differ
        // from native execution order, and a retry has its own slot.
        let mut capture = profile.clone();
        assert!(!capture.env.contains_key("TEST_CAPTURE_SCREENSHOTS"));
        capture
            .env
            .insert("TEST_CAPTURE_SCREENSHOTS".into(), "1".into());
        capture.retries = 1;
        let selected: Vec<_> = selection.iter().rev().cloned().collect();
        assert!(selected[0].ends_with("named"));
        let (failed, images) = invoke(
            temp.path(),
            capture.execution(&selected).unwrap(),
            capture.screenshots(&selected),
        )
        .await;
        assert_ne!(failed.code, Some(0));
        assert_eq!(images, ["screenshot-1-1.png", "screenshot-1-2.png"]);
        let replay = capture.parse(
            &selected,
            &failed.stdout,
            None,
            failed.files.get("events.jsonl").map(String::as_str),
        );
        assert_eq!(
            replay
                .attempts
                .iter()
                .filter(|a| a.outcome == Outcome::Failed && a.native_id == selected[0])
                .count(),
            2
        );
    }
    for b in bindings {
        let result = parsed
            .attempts
            .iter()
            .find(|a| a.native_id == b.native_id)
            .unwrap();
        let (native, observation) = match b.variant_id.as_str() {
            "empty" => (Outcome::Passed, Outcome::Passed),
            "blocked" if runner == "cargo" => (Outcome::Passed, Outcome::Blocked),
            "blocked" => (Outcome::Skipped, Outcome::Blocked),
            _ => (Outcome::Failed, Outcome::Failed),
        };
        assert_eq!(result.outcome, native, "{run:?}");
        assert_eq!(result.observations.len(), 1, "{run:?}");
        let o = &result.observations[0];
        assert_eq!(o.check_id, "title");
        assert_eq!(o.step_id, "send");
        assert_eq!(o.actual, json!(null));
        assert_eq!(o.outcome, observation);
        if observation == Outcome::Blocked {
            assert_eq!(o.reason, "Missing product executable");
        }
    }
}

#[tokio::test]
#[ignore = "requires Linux worker with pytest"]
async fn generated_pytest_selectors_and_assertions() {
    exercise(
        "pytest",
        r#"def exercise(probe):
    if probe.variant == "blocked":
        return probe.blocked("title", "Missing product executable")
    assert (probe.fixtures / "sample.json").is_file()
    probe.check("title", None)
"#,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires Linux worker with offline Rust toolchain"]
async fn generated_cargo_selectors_and_assertions() {
    exercise(
        "cargo",
        r#"fn exercise(probe: &Probe) {
        if probe.variant == "blocked" {
            return probe.blocked("title", "Missing product executable");
        }
        assert!(probe.fixtures.join("sample.json").is_file());
        let supplied: &'static str = probe.input("title");
        let expected: String = probe.expected("title");
        assert_eq!(expected, supplied);
        probe.check("title", "null", expected == "null");
    }"#,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires Linux worker with serde_json 1 in its offline Cargo registry"]
async fn generated_cargo_can_inspect_json_when_the_product_does_not_reexport_the_parser() {
    exercise(
        "cargo",
        r#"use serde_json::Value;
        fn exercise(probe: &Probe) {
            if probe.variant == "blocked" {
                return probe.blocked("title", "Missing product executable");
            }
            let expected: Value = serde_json::from_str(&probe.expected("title")).unwrap();
            probe.check("title", "null", expected.is_null());
        }"#,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires Linux worker with Playwright and Chromium"]
async fn generated_playwright_selectors_and_assertions() {
    exercise(
        "playwright",
        r#"async function exercise(probe, page) {
        if (probe.variant === 'blocked') return probe.blocked('title', 'Missing product executable')
        const assert = require('node:assert/strict')
        for (const number of [Number.MAX_SAFE_INTEGER + 1, Infinity, NaN]) {
            assert.throws(() => probe.check('title', [number], true), RangeError)
        }
        await page.setContent('<h1>Document</h1>')
        probe.check('title', await page.locator('h1').getAttribute('title'))
    }"#,
    )
    .await;
}
