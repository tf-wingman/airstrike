//! Opt in with cargo test -p airstrike-runner --test native -- --ignored.
//! Each fixture deliberately includes a failing test outside the selection.

#![cfg(target_os = "linux")]

use std::{fs, path::Path, time::Duration};

use airstrike_runner::{Invocation, Outcome::*, Parsed, RunProfile};
use airstrike_sandbox as sandbox;
use serde_json::{Value, json};
use tokio::sync::watch;

async fn invoke(tests: &Path, command: Invocation) -> sandbox::Outcome {
    let mut job = sandbox::Invocation::new(
        tests.to_owned(),
        None,
        command.program,
        command.args,
        Duration::from_secs(30),
    );
    job.env = command.env;
    job.inputs = command.files;
    job.outputs = command.report.into_iter().chain(command.events).collect();
    let (_control, cancel) = watch::channel(false);
    let result = sandbox::run(&job, cancel).await.unwrap();
    assert!(
        result.issues.is_empty() && result.cleanup_error.is_none() && !result.truncated,
        "{result:?}"
    );
    result
}

async fn exercise(profile: Value, files: &[(&str, &str)], selection: &[&str]) -> Parsed {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let plan: RunProfile = serde_json::from_value(profile).unwrap();
    let list = invoke(dir.path(), plan.collection().unwrap()).await;
    assert_eq!(list.code, Some(0), "{list:?}");
    let ids = plan
        .discover(&list.stdout)
        .unwrap_or_else(|e| panic!("{e}: {list:?}"));
    let selected: Vec<_> = selection.iter().map(|s| String::from(*s)).collect();
    assert!(
        ids.len() > selected.len() && selected.iter().all(|s| ids.contains(s)),
        "{ids:?}"
    );
    let command = plan.execution(&selected).unwrap();
    let run = invoke(dir.path(), command.clone()).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let result = plan.parse(
        &selected,
        &run.stdout,
        command
            .report
            .as_ref()
            .and_then(|f| run.files.get(f))
            .map(String::as_str),
        command
            .events
            .as_ref()
            .and_then(|f| run.files.get(f))
            .map(String::as_str),
    );
    assert!(
        result.issues.is_empty() && result.unknown.is_empty(),
        "{result:?} from {run:?}"
    );
    result
}

#[tokio::test]
#[ignore = "requires a Linux worker with pytest"]
async fn pytest_collects_parameterized_cli_checks_and_records_nonzero_exit() {
    let result = exercise(
        json!({"schema_version":1,"id":"cli","runner":"pytest","args":["tests"]}),
        &[(
            "tests/test_command.py",
            r#"
import json, os, pytest, subprocess, sys
@pytest.mark.parametrize('label', ['a::b c', 'other'])
def test_exit(label, request):
    assert label != 'other'
    code = subprocess.run([sys.executable, '-c', 'raise SystemExit(2)']).returncode
    with open(os.environ['AIRSTRIKE_EVENTS'], 'a') as log:
        print(json.dumps(dict(native_id=request.node.nodeid, step_id='call',
            check_id='exit', actual=code, outcome='passed' if code == 2 else 'failed')), file=log)
    assert code == 2
"#,
        )],
        &["tests/test_command.py::test_exit[a::b c]"],
    )
    .await;
    assert_eq!(result.attempts.len(), 1);
    assert_eq!(result.attempts[0].outcome, Passed);
    assert_eq!(result.attempts[0].observations[0].actual, json!(2));
}

#[tokio::test]
#[ignore = "requires a Linux worker with Rust and a linker"]
async fn cargo_exact_filters_exclude_tests_with_a_shared_name_prefix() {
    let profile = json!({
        "schema_version":1, "id":"native", "runner":"cargo",
        "args":["--manifest-path","tests/unit/Cargo.toml"]
    });
    let manifest = "[package]\nname='sample'\nversion='1.0.0'\nedition='2024'";
    let lib = r#"
mod api {
    #[test] fn write() {}
    #[test] fn write_more() { panic!("outside selection"); }
    #[test] #[ignore = "missing sdk"] fn read() {}
}"#;
    let result = exercise(
        profile,
        &[
            ("tests/unit/Cargo.toml", manifest),
            ("tests/unit/src/lib.rs", lib),
        ],
        &["api::write", "api::read"],
    )
    .await;
    assert_eq!(result.attempts.len(), 2);
    assert_eq!(result.attempts[0].outcome, Skipped);
    assert_eq!(result.attempts[1].outcome, Passed);
}

#[tokio::test]
#[ignore = "requires a Linux worker with Playwright Test"]
async fn playwright_list_selects_only_one_project_and_reports_both_attempts() {
    let result = exercise(
        json!({"schema_version":1,"id":"ui","runner":"playwright",
        "args":["--config","tests/ui/playwright.config.js"],"retries":1}),
        &[
            (
                "tests/ui/playwright.config.js",
                "module.exports = { testDir: '.', projects: [{name:'first'}, {name:'second'}] }",
            ),
            (
                "tests/ui/example.spec.js",
                r#"
const {test, expect} = require('@playwright/test');
test.describe('file', () => {
    test('save', async ({}, info) => {
        expect(info.project.name).toBe('second');
        expect(info.retry).toBe(1);
    });
});
"#,
            ),
        ],
        &["[second] › example.spec.js › file › save"],
    )
    .await;
    assert_eq!(result.attempts.len(), 2);
    assert_eq!(result.attempts[0].outcome, Failed);
    assert_eq!(result.attempts[1].outcome, Passed);
}
