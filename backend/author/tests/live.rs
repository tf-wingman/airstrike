//! Manual integration check for the actual Codex app-server and Linux worker.
//! Use an artificial product. A deliberately changed boundary must fail.
#![cfg(target_os = "linux")]

use std::{fs, path::Path, time::Duration};

use airstrike_author::implement;
use airstrike_codex::Client;
use airstrike_harness::{Project, Stage};
use airstrike_planner::{Budget, Obligation, Plan, SCOPE_PATH};
use airstrike_report::{TEMPLATE_PATH, Template};
use airstrike_runner::{Binding, Invocation, Outcome, RunProfile};
use airstrike_sandbox as sandbox;
use anyhow::{Context, Result};
use serde_json::json;
use tokio::sync::{mpsc, watch};

async fn invoke(tests: &Path, source: &Path, command: Invocation) -> Result<sandbox::Outcome> {
    let mut request = sandbox::Invocation::new(
        tests.into(),
        Some(source.into()),
        command.program,
        command.args,
        Duration::from_secs(20),
    );
    request.inputs = command.files;
    request.env = command.env;
    request.outputs = command.report.into_iter().chain(command.events).collect();
    let (_tx, rx) = watch::channel(false);
    let out = sandbox::run(&request, rx).await?;
    assert!(
        out.issues.is_empty() && out.cleanup_error.is_none(),
        "{out:?}"
    );
    Ok(out)
}

#[tokio::test]
#[ignore = "uses live local Codex turns and sandboxed pytest"]
async fn generated_tests_distinguish_the_product_from_a_regression() -> Result<()> {
    let source = tempfile::tempdir()?;
    let tests = tempfile::tempdir()?;
    let cwd = tempfile::tempdir()?;
    let module = source.path().join("orders.py");
    let product = "def quote_cents(units):\n    return units * (12 if units < 5 else 10)\n";
    fs::write(&module, product)?;
    let case = json!({
        "schema_version":1,"id":"quote","revision":2,"title":"Quote at the volume discount boundary","suite_id":"checkout",
        "obligation_ids":["discount"],"guarantee":"At five units or more the price is ten cents each.",
        "actor":"customer","operation":"quote_cents","boundary":"Call orders.quote_cents in Python directly.",
        "basis":"orders.py:1","risk":"The discount applies one unit too late.",
        "method":"example","implementation":"direct","setup":"Import the orders module.","cleanup":"No persistent state.",
        "variants":[{"id":"four","inputs":{"units":4},"expected":{"total":48}},
                    {"id":"five","inputs":{"units":5},"expected":{"total":50}}],
        "steps":[{"id":"quote","action":"Quote the selected quantity.","inputs":["units"],
                    "checks":[{"id":"total","observed":"quoted cents","comparison":"eq","evidence":"integer return value"}]}]
    });
    let plan = Plan {
        schema_version: 1,
        inputs_sha256: None,
        source_revision: "manual-check".into(),
        test_revision: "design".into(),
        catalog_version: 1,
        budget: Budget {
            max_cases: 1,
            runner_secs: 60,
            estimated_secs: 1,
            unpriced: 0,
        },
        obligations: vec![Obligation {
            id: "discount".into(),
            selected: true,
            decision: "include".into(),
            suite: "Checkout".into(),
            implementation: "direct".into(),
            method: "example".into(),
            evidence: vec!["orders.py:1".into()],
            ..Default::default()
        }],
        selected: vec!["discount".into()],
        required_obligations: vec!["discount".into()],
        gaps: vec![],
    };
    for (name, contents) in [("cases/quote.json", case), (SCOPE_PATH, json!(plan))] {
        let path = tests.path().join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, contents.to_string())?;
    }
    let (events, mut received) = mpsc::unbounded_channel();
    let ctx = Stage::new(
        "implement",
        Project {
            name: "Orders".into(),
            source_revision: "manual-check".into(),
            test_revision: "design".into(),
            targets: json!([{"id":"local","runners":["pytest"],"build":"manual-check"}]),
            max_cases: 1,
            parallel: 1,
            timeout_secs: 120,
            runner_secs: 60,
            ..Default::default()
        },
        Some(source.path().into()),
        tests.path().into(),
        String::new(),
        json!(null),
        Client::new(cwd.path()),
        3,
        events,
    );
    let output = implement(&ctx).await?;
    while let Ok(event) = received.try_recv() {
        if let airstrike_harness::Event::Failed { reason, .. } = event {
            eprintln!("{reason}");
        }
    }
    assert!(output.gaps.is_empty(), "{:?}", output.gaps);
    Template::parse(&output.files[TEMPLATE_PATH])?;
    let profile: RunProfile = serde_json::from_str(
        output
            .files
            .iter()
            .find(|(path, _)| path.starts_with("profiles/"))
            .context("Missing generated profile")?
            .1,
    )?;
    let bindings: Vec<Binding> =
        serde_json::from_str(&output.files[&format!("bindings/{}.json", profile.id)])?;
    assert_eq!(bindings.len(), 2);
    assert!(
        bindings
            .iter()
            .all(|b| b.case_id == "quote" && b.revision == 2 && b.check_ids == ["total"])
    );
    for (asset, data) in output.files {
        let path = tests.path().join(asset);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
    }
    let selection: Vec<_> = bindings.iter().map(|b| b.native_id.clone()).collect();
    let list = invoke(tests.path(), source.path(), profile.collection()?).await?;
    assert_eq!(list.code, Some(0), "{list:?}");
    let ids = profile.discover(&list.stdout)?;
    assert!(selection.iter().all(|id| ids.contains(id)), "{ids:?}");
    for regression in [false, true] {
        if regression {
            fs::write(&module, product.replace("< 5", "<= 5"))?;
        }
        let run = invoke(tests.path(), source.path(), profile.execution(&selection)?).await?;
        let result = profile.parse(
            &selection,
            &run.stdout,
            run.files.get("junit.xml").map(String::as_str),
            run.files.get("events.jsonl").map(String::as_str),
        );
        assert!(
            result.issues.is_empty() && result.unknown.is_empty(),
            "{result:?}"
        );
        for b in &bindings {
            let expected = if regression && b.variant_id == "five" {
                Outcome::Failed
            } else {
                Outcome::Passed
            };
            let attempt = result
                .attempts
                .iter()
                .find(|a| a.native_id == b.native_id)
                .context("Missing native result")?;
            assert_eq!(attempt.outcome, expected, "{run:?}");
            assert_eq!(attempt.observations.len(), 1);
            assert_eq!(attempt.observations[0].outcome, expected);
        }
    }
    Ok(())
}
