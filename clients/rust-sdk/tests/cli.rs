mod support;

use std::process::Stdio;
use support::{ok, server};
use tokio::{io::AsyncWriteExt, process::Command};
use uuid::Uuid;

fn cli(url: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_airstrike"));
    command
        .env("AIRSTRIKE_URL", url)
        .env("AIRSTRIKE_TOKEN", "private-token")
        .env_remove("AIRSTRIKE_TOKEN_FILE");
    command
}

#[tokio::test]
async fn matrix_and_launch_help_map_testing_terms_to_stable_selectors() {
    let target = Uuid::new_v4().to_string();
    for (args, expected) in [
        (
            vec!["matrix", &target, "tick"],
            ["action:KEY", "Operation", "behavior:KEY"],
        ),
        (vec!["preview"], ["--case", "Test Case", "--behavior"]),
        (vec!["start"], ["--case", "Test Case", "--behavior"]),
    ] {
        let output = cli("http://127.0.0.1:1")
            .args(args)
            .arg("--help")
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let help = String::from_utf8(output.stdout).unwrap();
        for term in expected.into_iter().chain([
            "Expected Behavior",
            "Configuration",
            "--when <PARAMETER=VALUE>",
        ]) {
            assert!(help.contains(term), "Missing {term} in {help}");
        }
    }
    let output = cli("http://127.0.0.1:1")
        .args(["preview", &target, "--when", "role"])
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected PARAMETER=VALUE"));
}

#[tokio::test]
async fn matrix_reports_working_intent_and_uses_only_run_evidence_for_execution() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let table = serde_json::json!({
        "key":"vault","columns":["action:open","behavior:saved","behavior:closed","action:publish"],
        "variants":[{"config":{"os":"linux"},"cells":{
            "action:open":"required","behavior:saved":"off","action:publish":"not_applicable"
        }}]
    });
    let detail = serde_json::json!({
        "target":{"revision":6},"definition":{"matrices":[table]}
    })
    .to_string();
    let frozen = serde_json::json!({
        "plan":{"revision":3,"definition":{"matrices":[table]},
            "obligations":[{"key":"open-fact","action":"open","config":{"os":"linux"}},
                {"key":"other","action":"save","behavior":"saved","config":{"os":"linux"}}]},
        "assessment":{"cells":[{"obligation":"open-fact","verdict":"pass"},
            {"obligation":"other","verdict":"fail"}]}
    })
    .to_string();
    let (url, requests) = server([ok(&detail), ok(&detail), ok(&frozen)]).await;
    let mut results = Vec::new();
    for extra in [
        vec![],
        vec!["show", "vault"],
        vec!["show", "vault", "--run", &run],
    ] {
        let output = cli(&url)
            .args(["matrix", &target])
            .args(extra)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        results.push(serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap());
    }
    for intent in ["required", "off", "not_applicable", "undecided"] {
        assert_eq!(results[0]["matrices"][0][intent], 1);
    }
    assert_eq!(results[1]["revision"], 6);
    assert_eq!(results[1]["matrix"]["variants"], table["variants"]);
    assert_eq!(results[2]["revision"], 3);
    assert_eq!(results[2]["results"].as_array().unwrap().len(), 1);
    assert_eq!(results[2]["results"][0]["column"], "action:open");
    assert_eq!(results[2]["results"][0]["cell"]["light"], "green");
    assert_eq!(
        requests.await.unwrap()[2].line,
        format!("GET /api/v1/targets/{target}/runs/{run} HTTP/1.1")
    );
}

#[tokio::test]
async fn matrix_edit_respects_explicit_scope_and_replays_against_the_reviewed_revision() {
    let target = Uuid::new_v4().to_string();
    let key = Uuid::new_v4().to_string();
    let profiles = serde_json::json!([
        {"name":"Active roles","when":{"role":["viewer","editor","owner"]}}
    ]);
    let base = serde_json::json!({
        "dimensions":[{"key":"role","values":["viewer","editor","owner","guest"]}],
        "actions":[{"key":"save"},{"key":"restore"}],
        "matrices":[{"key":"editing","dimensions":["role"],"columns":["action:save","action:restore"],
            "profiles":profiles,
            "variants":[
                {"config":{"role":"editor"},"cells":{"action:save":"required"}},
                {"config":{"role":"viewer"},"cells":{"action:restore":"not_applicable"}}
            ]}]
    }).to_string();
    let saved = ok(r#"{"target":{"revision":10}}"#);
    let (url, requests) = server([
        ok(&base),
        ok(&base),
        saved.clone(),
        ok(&base),
        saved.clone(),
        ok(&base),
        saved,
    ])
    .await;
    let args = ["editing", "--revision", "9", "--reason", "Review scope"];
    let cases: [(&str, &[&str]); 4] = [
        (
            "tick",
            &["--when", "role=viewer", "--all-columns", "--dry-run"],
        ),
        (
            "tick",
            &[
                "--when",
                "role=viewer",
                "--all-columns",
                "--request-key",
                &key,
            ],
        ),
        ("untick", &["--column", "action:save", "--all-rows"]),
        ("generate", &["--fill", "required"]),
    ];
    let mut results = Vec::new();
    for (op, flags) in cases {
        let output = cli(&url)
            .args(["matrix", &target, op])
            .args(args)
            .args(flags)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        results.push(serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap());
    }
    assert_eq!(results[0]["saved"], false);
    assert_eq!(results[0]["skipped_cells"], 1);
    assert_eq!(results[1]["changed_cells"], 1);
    assert_eq!(results[1]["revision"], 10);
    assert_eq!(results[2]["changed_cells"], 2);
    assert_eq!(results[3]["added_variants"], 1);
    assert_eq!(results[3]["changed_cells"], 2);
    let requests = requests.await.unwrap();
    for i in [0, 1, 3, 5] {
        assert_eq!(
            requests[i].line,
            format!("GET /api/v1/targets/{target}/revisions/9 HTTP/1.1")
        );
    }
    assert_eq!(requests[2].headers["idempotency-key"], key);
    let edits: Vec<_> = [2, 4, 6]
        .map(|i| {
            assert_eq!(
                requests[i].line,
                format!("PUT /api/v1/targets/{target}/definition HTTP/1.1")
            );
            let body: serde_json::Value = serde_json::from_str(&requests[i].body).unwrap();
            assert_eq!(body["revision"], 9);
            assert_eq!(body["reason"], "Review scope");
            assert_eq!(body["definition"]["matrices"][0]["profiles"], profiles);
            body["definition"]["matrices"][0].clone()
        })
        .into();
    assert_eq!(
        edits[0]["variants"][1]["cells"]["action:restore"],
        "not_applicable"
    );
    assert_eq!(edits[0]["variants"][1]["cells"]["action:save"], "required");
    assert_eq!(edits[1]["variants"][0]["cells"]["action:save"], "off");
    assert_eq!(edits[2]["product"]["default"], "required");
    assert_eq!(edits[2]["variants"], serde_json::json!([]));
    let overrides = edits[2]["product"]["overrides"].as_array().unwrap();
    assert_eq!(overrides.len(), 2);
    assert_eq!(
        overrides[1]["cells"]["action:restore"]["intent"],
        "not_applicable"
    );
}

#[tokio::test]
async fn generation_counts_new_decisions_and_preserves_unset_cells_as_exceptions() {
    let target = Uuid::new_v4().to_string();
    let base = ok(r#"{
        "dimensions":[{"key":"role","values":["viewer","editor","owner"]}],
        "actions":[{"key":"save"},{"key":"restore"}],
        "matrices":[{"key":"editing","dimensions":["role"],"columns":["action:save","action:restore"],
            "variants":[{"config":{"role":"editor"},"cells":{"action:save":"required"}}]}]
    }"#);
    for (fill, expected) in [("required", 4), ("off", 4), ("undecided", 0)] {
        let (url, requests) = server([
            base.clone(),
            base.clone(),
            ok(r#"{"target":{"revision":10}}"#),
        ])
        .await;
        for dry_run in [true, false] {
            let mut command = cli(&url);
            command.args([
                "matrix",
                &target,
                "generate",
                "editing",
                "--revision",
                "9",
                "--reason",
                "Include all roles",
                "--fill",
                fill,
            ]);
            if dry_run {
                command.arg("--dry-run");
            }
            let output = command.output().await.unwrap();
            assert!(output.status.success(), "{output:?}");
            let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(result["added_variants"], 2);
            assert_eq!(result["changed_cells"], expected, "{fill}");
            assert_eq!(result["saved"], !dry_run);
        }
        let calls = requests.await.unwrap();
        assert!(calls[1].line.starts_with("GET "));
        let body: serde_json::Value = serde_json::from_str(&calls[2].body).unwrap();
        let matrix: airstrike_sdk::model::SpecMatrix =
            serde_json::from_value(body["definition"]["matrices"][0].clone()).unwrap();
        assert!(matrix.variants.is_empty());
        let product = matrix.product.as_ref().unwrap();
        let picked = product.variant([("role".into(), "editor".into())].into(), &matrix.columns);
        assert_eq!(
            serde_json::json!(picked.cells),
            serde_json::json!({"action:save":"required"})
        );
        assert_eq!(serde_json::json!(product.default), fill);
    }
}

#[tokio::test]
async fn products_can_be_paged_and_ticked_without_saving_virtual_rows() {
    let target = Uuid::new_v4().to_string();
    let base = ok(r#"{
        "dimensions":[{"key":"os","values":["mac","linux"]}],
        "matrices":[{"key":"edit","dimensions":["os"],"columns":["action:save"],"product":{"default":"off"}}]
    }"#);
    let (url, requests) = server([
        ok(r#"{"matrix":"edit","revision":2,"total":1,"rows":[{"config":{"os":"linux"},"cells":{"action:save":{"intent":"off"}}}]}"#),
        base,
        ok(r#"{"target":{"revision":3}}"#)
    ]).await;
    for flags in [
        vec![
            "page",
            "edit",
            "--revision",
            "2",
            "--when",
            "os=linux",
            "--limit",
            "1",
        ],
        vec![
            "tick",
            "edit",
            "--revision",
            "2",
            "--when",
            "os=linux",
            "--all-columns",
            "--reason",
            "Enable Linux",
        ],
    ] {
        let output = cli(&url)
            .args(["matrix", &target])
            .args(flags)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let calls = requests.await.unwrap();
    assert_eq!(
        calls[0].line,
        format!("POST /api/v1/targets/{target}/matrix/page HTTP/1.1")
    );
    let page: serde_json::Value = serde_json::from_str(&calls[0].body).unwrap();
    assert_eq!(page["when"]["os"][0], "linux");
    let body: serde_json::Value = serde_json::from_str(&calls[2].body).unwrap();
    let matrix = &body["definition"]["matrices"][0];
    assert_eq!(matrix["variants"], serde_json::json!([]));
    assert_eq!(matrix["product"]["overrides"][0]["config"]["os"], "linux");
    assert_eq!(
        matrix["product"]["overrides"][0]["cells"]["action:save"]["intent"],
        "required"
    );
}

#[tokio::test]
async fn matrix_diff_reads_two_pinned_revisions_and_returns_whole_changes() {
    let target = Uuid::new_v4().to_string();
    let before = serde_json::json!({
        "matrices":[{"key":"x","dimensions":["os"],"columns":["action:save"],"product":{"default":"required"}}]
    });
    let mut after = before.clone();
    after["matrices"][0]["product"]["overrides"] = serde_json::json!([
        {"config":{"os":"linux"},"cells":{"action:save":{"expected":{"text":"Refuse overwrite"}}}},
        {"config":{"os":"windows"},"cells":{"action:save":{"intent":"off"}}}
    ]);
    let (url, requests) = server([ok(&before.to_string()), ok(&after.to_string())]).await;
    let output = cli(&url)
        .args([
            "matrix", &target, "diff", "--from", "3", "--to", "8", "--limit", "1",
        ])
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["total"], 2);
    assert_eq!(report["next_offset"], 1);
    assert_eq!(report["changes"][0]["before"]["intent"], "required");
    assert_eq!(
        report["changes"][0]["after"]["expected"]["text"],
        "Refuse overwrite"
    );
    let calls = requests.await.unwrap();
    for (request, n) in calls.iter().zip([3, 8]) {
        assert_eq!(
            request.line,
            format!("GET /api/v1/targets/{target}/revisions/{n} HTTP/1.1")
        );
    }
}

#[tokio::test]
async fn matrix_commands_refuse_implicit_bulk_edits() {
    let target = Uuid::new_v4().to_string();
    let invalid: &[&[&str]] = &[
        &[],
        &["--all-rows"],
        &["--all-columns"],
        &["--all-rows", "--all-columns", "--when", "role=viewer"],
        &["--all-rows", "--all-columns", "--column", "action:save"],
    ];
    for flags in invalid {
        let result = cli("http://127.0.0.1:1")
            .args([
                "matrix",
                &target,
                "tick",
                "editing",
                "--revision",
                "2",
                "--reason",
                "Test",
            ])
            .args(*flags)
            .output()
            .await
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
    }
}

#[tokio::test]
async fn calibration_defaults_to_the_frozen_view_and_scopes_history_to_one_trial() {
    let (target, run, trial) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    let (url, requests) = server([
        ok(r#"{"groups":[{"agreements":2}]}"#),
        ok(r#"[{"verdict":"pass"},{"verdict":"inconclusive"}]"#),
    ])
    .await;
    let args = ["calibration", &target, &run];
    let view = cli(&url).args(args).output().await.unwrap();
    assert!(view.status.success());
    let json: serde_json::Value = serde_json::from_slice(&view.stdout).unwrap();
    assert_eq!(json["groups"][0]["agreements"], 2);
    let history = cli(&url)
        .args(args)
        .args(["history", "clarity", &trial])
        .output()
        .await
        .unwrap();
    assert!(history.status.success());
    let json: serde_json::Value = serde_json::from_slice(&history.stdout).unwrap();
    assert_eq!(json[0]["verdict"], "pass");
    assert_eq!(json[1]["verdict"], "inconclusive");
    let requests = requests.await.unwrap();
    let path = format!("GET /api/v1/targets/{target}/runs/{run}/calibration");
    assert_eq!(requests[0].line, format!("{path} HTTP/1.1"));
    assert_eq!(
        requests[1].line,
        format!("{path}/history?key=clarity&trial_id={trial} HTTP/1.1")
    );
}

#[tokio::test]
async fn calibration_appends_a_correction_only_from_the_supplied_review() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let key = Uuid::new_v4().to_string();
    let input = serde_json::json!({
        "assessment_digest":"frozen", "key":"clarity",
        "trial_id":Uuid::new_v4(), "attempt_id":Uuid::new_v4(),
        "verdict":"fail", "reason":"Missing the ending",
        "previous_id":Uuid::new_v4()
    });
    let (url, requests) = server([ok(&input.to_string())]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), input.to_string()).unwrap();
    let result = cli(&url)
        .args(["calibration", &target, &run, "record"])
        .arg(file.path())
        .args(["--request-key", &key])
        .output()
        .await
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let saved: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(saved["previous_id"], input["previous_id"]);
    let requests = requests.await.unwrap();
    assert_eq!(requests[0].headers["idempotency-key"], key);
    assert_eq!(
        requests[0].line,
        format!("POST /api/v1/targets/{target}/runs/{run}/calibration HTTP/1.1")
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&requests[0].body).unwrap(),
        input
    );
}

#[tokio::test]
async fn open_runs_excludes_history_pagination() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let (url, requests) = server([ok(&format!(r#"[{{"id":"{run}","status":"running"}}]"#))]).await;
    for args in [["--limit", "1"], ["--before", &run]] {
        let result = cli(&url)
            .args(["runs", &target, "--open"])
            .args(args)
            .output()
            .await
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
    }
    let output = cli(&url)
        .args(["runs", &target, "--open"])
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json[0]["id"], run);
    assert_eq!(
        requests.await.unwrap()[0].line,
        format!("GET /api/v1/targets/{target}/runs?open=true HTTP/1.1")
    );
}

#[tokio::test]
async fn runs_requests_a_page_only_when_given_a_limit_or_cursor() {
    let target = Uuid::new_v4().to_string();
    let run = Uuid::new_v4().to_string();
    let (url, requests) = server([ok("[]"), ok("[]"), ok("[]"), ok("[]")]).await;
    for limit in ["0", "201"] {
        let result = cli(&url)
            .args(["runs", &target, "--limit", limit])
            .output()
            .await
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
    }
    let options: [&[&str]; 4] = [
        &[],
        &["--limit", "1"],
        &["--before", &run],
        &["--limit", "200", "--before", &run],
    ];
    for args in options {
        let result = cli(&url)
            .args(["runs", &target])
            .args(args)
            .output()
            .await
            .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"[]\n");
    }
    let requests = requests.await.unwrap();
    let base = format!("GET /api/v1/targets/{target}/runs");
    assert_eq!(requests[0].line, format!("{base} HTTP/1.1"));
    assert_eq!(requests[1].line, format!("{base}?limit=1 HTTP/1.1"));
    assert_eq!(
        requests[2].line,
        format!("{base}?limit=50&before={run} HTTP/1.1")
    );
    assert_eq!(
        requests[3].line,
        format!("{base}?limit=200&before={run} HTTP/1.1")
    );
}

#[tokio::test]
async fn create_and_import_via_stdin_then_export_the_definition() {
    let target = Uuid::new_v4().to_string();
    let key = Uuid::new_v4().to_string();
    let (url, requests) = server([
        ok(&format!(r#"{{"id":"{target}"}}"#)),
        ok("{}"),
        ok(r#"{"definition":{"hosts":[{"key":"demo"}]}}"#),
    ])
    .await;
    let created = cli(&url)
        .args(["create", "Example", "--source-revision", "v1"])
        .output()
        .await
        .unwrap();
    assert!(created.status.success());
    let json: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    assert_eq!(json["id"], target);

    let mut importer = cli(&url)
        .args([
            "import",
            &target,
            "-",
            "--revision",
            "3",
            "--reason",
            "Add Host",
            "--request-key",
            &key,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    importer
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"hosts":[{"key":"demo"}]}"#)
        .await
        .unwrap();
    assert!(importer.wait_with_output().await.unwrap().status.success());
    let exported = cli(&url)
        .args(["definition", &target])
        .output()
        .await
        .unwrap();
    let definition: serde_json::Value = serde_json::from_slice(&exported.stdout).unwrap();
    assert_eq!(definition["hosts"][0]["key"], "demo");

    let requests = requests.await.unwrap();
    assert_eq!(requests[0].line, "POST /api/v1/targets HTTP/1.1");
    assert_eq!(requests[1].headers["idempotency-key"], key);
    let edit: serde_json::Value = serde_json::from_str(&requests[1].body).unwrap();
    assert_eq!(edit["revision"], 3);
    assert_eq!(edit["definition"], definition);
}

#[tokio::test]
async fn unknown_delivery_and_conflict_have_distinct_exit_codes() {
    let (url, requests) = server([String::new(), "HTTP/1.1 409 Conflict\r\n\r\n".into()]).await;
    let unknown = cli(&url).args(["create", "demo"]).output().await.unwrap();
    assert_eq!(unknown.status.code(), Some(3));
    let conflict = cli(&url).args(["create", "demo"]).output().await.unwrap();
    assert_eq!(conflict.status.code(), Some(4));
    let requests = requests.await.unwrap();
    let stderr = String::from_utf8(unknown.stderr).unwrap();
    assert!(stderr.contains(&requests[0].headers["idempotency-key"]));
    assert!(!stderr.contains("private-token"));
    assert!(unknown.stdout.is_empty());
}

#[tokio::test]
async fn preview_and_start_support_saved_plans_or_explicit_digest_and_scope() {
    let target = Uuid::new_v4().to_string();
    let scope = serde_json::json!({"host":"vm","campaign":"smoke","matrix":"editing","cases":["open"],"behaviors":["reads"],
        "when":{"os":["a","b"]},"seed":7,"policy":"exhaustive","slice":{"number":1048576,"rows":1}});
    let range =
        serde_json::json!({"first":1048576,"last":1048576,"total":1048576,"slices":1048576});
    let plan = serde_json::json!({"target_id":target,"scope":scope,"digest":"v1","configuration_range":range});
    let (url, requests) = server([ok(&plan.to_string()), ok("{}"), ok("{}")]).await;
    let flags = [
        "--host",
        "vm",
        "--campaign",
        "smoke",
        "--matrix",
        "editing",
        "--case",
        "open",
        "--behavior",
        "reads",
        "--when",
        "os=a",
        "--when",
        "os=b",
        "--policy",
        "exhaustive",
        "--seed",
        "7",
        "--slice",
        "1048576",
        "--slice-rows",
        "1",
    ];
    let preview = cli(&url)
        .args(["preview", &target])
        .args(flags)
        .output()
        .await
        .unwrap();
    assert!(preview.status.success(), "{:?}", preview);
    let reviewed: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(reviewed["configuration_range"], range);
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), preview.stdout).unwrap();
    let start = cli(&url)
        .args(["start", &target, "--plan"])
        .arg(file.path())
        .output()
        .await
        .unwrap();
    assert!(start.status.success(), "{:?}", start);
    let explicit = cli(&url)
        .args(["start", &target, "--digest", "v1"])
        .args(flags)
        .output()
        .await
        .unwrap();
    assert!(explicit.status.success(), "{:?}", explicit);
    let requests = requests.await.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&requests[0].body).unwrap(),
        scope
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&requests[1].body).unwrap(),
        serde_json::json!({"scope":scope,"digest":"v1"})
    );
    assert_eq!(requests[1].body, requests[2].body);

    let mixed = cli(&url)
        .args(["start", &target, "--plan"])
        .arg(file.path())
        .args(["--host", "other"])
        .output()
        .await
        .unwrap();
    assert_eq!(mixed.status.code(), Some(2));
    let mixed_matrix = cli(&url)
        .args(["start", &target, "--plan"])
        .arg(file.path())
        .args(["--matrix", "export"])
        .output()
        .await
        .unwrap();
    assert_eq!(mixed_matrix.status.code(), Some(2));
    let other = cli(&url)
        .args(["start", &Uuid::new_v4().to_string(), "--plan"])
        .arg(file.path())
        .output()
        .await
        .unwrap();
    assert!(
        String::from_utf8(other.stderr)
            .unwrap()
            .contains("different Target")
    );
}

#[tokio::test]
async fn matrix_selection_cannot_be_empty_or_disappear_from_the_preview() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([ok(r#"{"scope":{},"digest":"wrong"}"#)]).await;
    let empty = cli(&url)
        .args(["preview", &target, "--matrix", ""])
        .output()
        .await
        .unwrap();
    assert_eq!(empty.status.code(), Some(2));
    let wrong = cli(&url)
        .args(["preview", &target, "--matrix", "editing"])
        .output()
        .await
        .unwrap();
    assert!(!wrong.status.success());
    assert!(wrong.stdout.is_empty());
    assert!(
        String::from_utf8(wrong.stderr)
            .unwrap()
            .contains("different Spec Matrix")
    );
    assert_eq!(requests.await.unwrap().len(), 1);
}

#[tokio::test]
async fn configuration_slices_are_optional_and_preserve_decimal_bounds() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([ok("{}"), ok("{}"), ok("{}")]).await;
    let flags: &[&[&str]] = &[
        &[],
        &["--slice", "010", "--slice-rows", "00012"],
        &["--slice", "4294967295", "--slice-rows", "16384"],
    ];
    for args in flags {
        let output = cli(&url)
            .args(["preview", &target])
            .args(*args)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let requests = requests.await.unwrap();
    let body = |i: usize| serde_json::from_str::<serde_json::Value>(&requests[i].body).unwrap();
    assert!(body(0).get("slice").is_none());
    assert_eq!(body(1)["slice"], serde_json::json!({"number":10,"rows":12}));
    assert_eq!(
        body(2)["slice"],
        serde_json::json!({"number":u32::MAX,"rows":16384})
    );
}

#[tokio::test]
async fn configuration_slices_require_a_bounded_pair_and_reject_conflicting_selectors() {
    let target = Uuid::new_v4().to_string();
    let (url, _) = server([]).await;
    let invalid: &[&[&str]] = &[
        &["--slice", "1"],
        &["--slice-rows", "1"],
        &["--slice", "000", "--slice-rows", "1"],
        &["--slice", "-1", "--slice-rows", "1"],
        &["--slice", "4294967296", "--slice-rows", "1"],
        &["--slice", "1", "--slice-rows", "0"],
        &["--slice", "1", "--slice-rows", "16385"],
    ];
    for args in invalid {
        let result = cli(&url)
            .args(["preview", &target])
            .args(*args)
            .output()
            .await
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}");
    }
    let flags = ["--slice", "1", "--slice-rows", "1"];
    let mixed = cli(&url)
        .args(["start", &target, "--plan", "file"])
        .args(flags)
        .output()
        .await
        .unwrap();
    assert_eq!(mixed.status.code(), Some(2));
    for command in [
        vec!["preview", &target],
        vec!["start", &target, "--digest", "v1"],
    ] {
        let pairwise = cli(&url)
            .args(command)
            .args(flags)
            .args(["--policy", "pairwise"])
            .output()
            .await
            .unwrap();
        assert!(
            String::from_utf8(pairwise.stderr)
                .unwrap()
                .contains("pairwise coverage")
        );
    }
}

fn summary(run: &str, status: &str) -> String {
    ok(&serde_json::json!({"id": run, "status": status}).to_string())
}

#[tokio::test]
async fn wait_polls_only_the_selected_summary_until_the_run_finishes() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let (url, requests) = server([
        summary(&run, "running"),
        summary(&run, "finished"),
        ok(r#"{"status":"finished","assessment":{"verdict":"pass"}}"#),
    ])
    .await;
    let output = cli(&url)
        .args(["run", &target, &run, "--wait"])
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["assessment"]["verdict"], "pass");
    let requests = requests.await.unwrap();
    let path = format!("GET /api/v1/targets/{target}/runs/{run}");
    assert_eq!(requests[0].line, format!("{path}/summary HTTP/1.1"));
    assert_eq!(requests[1].line, requests[0].line);
    assert_eq!(requests[2].line, format!("{path} HTTP/1.1"));
}

#[tokio::test]
async fn check_emits_frozen_results_and_fails_closed_for_ci() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    for (status, verdict, code) in [
        ("finished", "pass", 0),
        ("finished", "fail", 5),
        ("blocked", "pass", 5),
    ] {
        let result = serde_json::json!({"status":status,"assessment":{"verdict":verdict}});
        let (url, requests) = server([summary(&run, status), ok(&result.to_string())]).await;
        let output = cli(&url)
            .args(["run", &target, &run, "--check"])
            .output()
            .await
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["assessment"]["verdict"], verdict);
        let requests = requests.await.unwrap();
        let path = format!("GET /api/v1/targets/{target}/runs/{run}");
        assert_eq!(requests[0].line, format!("{path}/summary HTTP/1.1"));
        assert_eq!(requests[1].line, format!("{path} HTTP/1.1"));
    }
}

#[tokio::test]
async fn keep_agents_preserves_the_selected_revision_and_allows_new_keys() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([
        ok(r#"{"agents":[{"key":"coordinator","model":"pinned"}]}"#),
        ok("{}"),
    ])
    .await;
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        br#"{"agents":[{"key":"coordinator","model":"overwritten"},{"key":"explore"}]}"#,
    )
    .unwrap();
    let output = cli(&url)
        .args(["import", &target])
        .arg(file.path())
        .args([
            "--revision",
            "3",
            "--reason",
            "Load example",
            "--keep-agents",
        ])
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let requests = requests.await.unwrap();
    assert_eq!(
        requests[0].line,
        format!("GET /api/v1/targets/{target}/revisions/3 HTTP/1.1")
    );
    let saved: serde_json::Value = serde_json::from_str(&requests[1].body).unwrap();
    let agents = saved["definition"]["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0]["model"], "pinned");
    assert_eq!(agents[1]["key"], "explore");
}

#[tokio::test]
async fn following_logs_deduplicates_pages_and_drains_the_tail_after_completion() {
    let (target, run, job) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    let (url, requests) = server([
        ok(r#"{"entries":[{"sequence":4}],"next":4,"more":true}"#),
        ok(r#"{"entries":[{"sequence":4},{"sequence":7}],"next":7}"#),
        summary(&run, "finished"),
        ok(r#"{"entries":[{"sequence":9}],"next":9}"#),
    ])
    .await;
    let output = cli(&url)
        .args([
            "logs", &target, &run, "--job", &job, "--after", "3", "--follow",
        ])
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let lines = String::from_utf8(output.stdout).unwrap();
    let sequences: Vec<_> = lines
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["sequence"]
                .as_i64()
                .unwrap()
        })
        .collect();
    assert_eq!(sequences, [4, 7, 9]);
    let requests = requests.await.unwrap();
    assert_eq!(
        requests[2].line,
        format!("GET /api/v1/targets/{target}/runs/{run}/summary HTTP/1.1")
    );
    assert!(requests[3].line.contains(&format!("job_id={job}&after=7")));
}

#[tokio::test]
async fn stalled_event_cursor_stops_instead_of_spinning() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([ok(r#"{"next":4,"more":true}"#)]).await;
    let output = cli(&url)
        .args(["events", &target, "--after", "4", "--follow"])
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cursor did not advance")
    );
    assert!(
        requests.await.unwrap()[0]
            .line
            .contains("after=4&limit=100&wait_ms=15000")
    );
}

#[tokio::test]
async fn reports_are_verbatim_when_piped_and_evidence_requires_a_new_output_path() {
    let (target, run, artifact) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    let (url, requests) =
        server([ok(r#"{"verdict":"pass"}"#), ok("first"), ok("replacement")]).await;
    let report = cli(&url)
        .args(["report", &target, &run, "--format", "json"])
        .output()
        .await
        .unwrap();
    assert_eq!(report.stdout, br#"{"verdict":"pass"}"#);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("chosen-file");
    for code in [0, 1] {
        let output = cli(&url)
            .args(["artifact", &target, &run, &artifact, "--output"])
            .arg(&path)
            .output()
            .await
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        assert!(output.stdout.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
    }
    assert!(
        requests.await.unwrap()[0]
            .line
            .contains("/report?format=json")
    );
}

#[tokio::test]
async fn chat_submission_is_explicit_and_returns_only_the_acknowledgment() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([ok(r#"{"status":"queued"}"#)]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "/review Summarize this Target").unwrap();
    let output = cli(&url)
        .args(["message", &target])
        .arg(file.path())
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let message: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(message["status"], "queued");
    let submitted: serde_json::Value =
        serde_json::from_str(&requests.await.unwrap()[0].body).unwrap();
    assert_eq!(submitted["agent"], "coordinator");
    assert_eq!(submitted["content"], "/review Summarize this Target");
}

#[tokio::test]
async fn resolution_requires_confirmation_and_a_verification_note() {
    let (target, incident) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let args = ["incident", &target, &incident, "resolve", "--revision", "9"];
    let (url, requests) = server([ok("{}")]).await;
    let note = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(note.path(), "Verified cleanup").unwrap();
    for (confirm, with_note) in [(false, true), (true, false), (true, true)] {
        let mut command = cli(&url);
        command.args(args);
        if confirm {
            command.arg("--confirm-resolution");
        }
        if with_note {
            command.arg("--note-file").arg(note.path());
        }
        let result = command.output().await.unwrap();
        assert_eq!(result.status.success(), confirm && with_note);
    }
    let request = &requests.await.unwrap()[0];
    let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"revision":9,"command":"resolve","note":"Verified cleanup"})
    );
}

#[tokio::test]
async fn access_removal_is_explicit_and_typos_are_rejected() {
    let (target, principal) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let (url, requests) = server([ok("[]")]).await;
    let typo = cli(&url)
        .args(["member", &target, &principal, "read"])
        .output()
        .await
        .unwrap();
    assert_eq!(typo.status.code(), Some(2));
    let removed = cli(&url)
        .args(["member", &target, &principal, "remove"])
        .output()
        .await
        .unwrap();
    assert!(removed.status.success());
    assert_eq!(requests.await.unwrap()[0].body, r#"{"access":null}"#);
}

#[tokio::test]
async fn a_closed_output_pipe_cannot_mask_a_failed_ci_gate() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let (url, _) = server([
        summary(&run, "finished"),
        ok(r#"{"status":"finished","assessment":{"verdict":"fail"}}"#),
    ])
    .await;
    let mut process = cli(&url)
        .args(["run", &target, &run, "--check"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(process.stdout.take());
    let output = process.wait_with_output().await.unwrap();
    assert_eq!(output.status.code(), Some(5));
}

#[tokio::test]
async fn each_control_keeps_the_reviewed_revision_and_the_explicit_job_scope() {
    let (target, run, job) = (
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    );
    let commands = ["start", "stop", "resume", "abort", "retry", "rerun"];
    let (url, requests) = server(commands.map(|_| ok("{}"))).await;
    for command in commands {
        let mut process = cli(&url);
        process.args(["control", &target, &run, command, "--revision", "11"]);
        if command != "rerun" {
            process.args(["--job", &job]);
        }
        let output = process.output().await.unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    for (request, command) in requests.await.unwrap().into_iter().zip(commands) {
        assert_eq!(
            request.line,
            format!("POST /api/v1/targets/{target}/runs/{run}/control HTTP/1.1")
        );
        let scope = (command != "rerun").then_some(&job);
        let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"command":command,"job_id":scope,"revision":11})
        );
    }
}

#[tokio::test]
async fn cli_omits_authorization_only_when_no_credentials_are_configured() {
    let (url, requests) = server([ok(r#"{"name":"Shared"}"#)]).await;
    let invalid = cli(&url)
        .env("AIRSTRIKE_TOKEN", "")
        .arg("me")
        .output()
        .await
        .unwrap();
    assert!(!invalid.status.success());
    let open = cli(&url)
        .env_remove("AIRSTRIKE_TOKEN")
        .arg("me")
        .output()
        .await
        .unwrap();
    assert!(open.status.success());
    assert!(String::from_utf8(open.stdout).unwrap().contains("Shared"));
    assert!(
        !requests.await.unwrap()[0]
            .headers
            .contains_key("authorization")
    );
}

#[tokio::test]
async fn cli_reads_private_token_files_without_exposing_secrets_in_diagnostics() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "file-credential\r\n").unwrap();
    let (url, requests) = server([ok("{}")]).await;
    let ambiguous = cli(&url)
        .env("AIRSTRIKE_TOKEN_FILE", file.path())
        .arg("me")
        .output()
        .await
        .unwrap();
    assert_eq!(ambiguous.status.code(), Some(1));
    let stderr = String::from_utf8(ambiguous.stderr).unwrap();
    assert!(stderr.contains("exactly one"));
    assert!(!stderr.contains("file-credential"));
    assert!(!stderr.contains("private-token"));
    let operator = cli(&url)
        .env_remove("AIRSTRIKE_TOKEN")
        .env("AIRSTRIKE_TOKEN_FILE", file.path())
        .arg("me")
        .output()
        .await
        .unwrap();
    assert!(operator.status.success());
    assert_eq!(
        requests.await.unwrap()[0].headers["authorization"],
        "Bearer file-credential"
    );
}

#[tokio::test]
async fn provisional_judge_decisions_require_explicit_ci_acceptance_without_changing_json() {
    let (target, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    for (status, verdict, allow, expected) in [
        ("finished", "pass", false, 5),
        ("finished", "pass", true, 0),
        ("finished", "fail", true, 5),
        ("error", "pass", true, 5),
    ] {
        let snapshot = serde_json::json!({
            "status":status,
            "assessment":{"verdict": verdict, "checks":[
                {"verdict":"pass"},
                {"provisional":true,"verdict":"pass","reason":"private grading note"}
            ]}
        });
        let (url, _) = server([summary(&run, status), ok(&snapshot.to_string())]).await;
        let mut command = cli(&url);
        command.args(["run", &target, &run, "--check"]);
        if allow {
            command.arg("--allow-provisional");
        }
        let output = command.output().await.unwrap();
        assert_eq!(output.status.code(), Some(expected));
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["assessment"]["verdict"], verdict);
        assert_eq!(result["assessment"]["checks"][1]["provisional"], true);
        let notice = String::from_utf8(output.stderr).unwrap();
        assert!(notice.contains("provisional") && notice.contains("assessment.checks"));
        assert!(!notice.contains("private grading note"));
        if !allow {
            assert!(notice.contains("--allow-provisional"));
        }
    }
    let (url, _) = server([]).await;
    let output = cli(&url)
        .args(["run", &target, &run, "--wait", "--allow-provisional"])
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("--check")
    );
}

#[tokio::test]
async fn all_json_inputs_reject_duplicate_decoded_keys_before_contacting_the_server() {
    let target = Uuid::new_v4().to_string();
    let run = Uuid::new_v4().to_string();
    let (url, _) = server([]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    let path = file.path().to_str().unwrap();
    for (args, input, message) in [
        (
            vec!["calibration", &target, &run, "record", path],
            r#"{"reason":"private","r\u0065ason":"changed"}"#,
            "duplicate JSON object key",
        ),
        (
            vec!["calibration", &target, &run, "record", path],
            r#"{"key":"private","verdict":"pass"}"#,
            "missing field 'assessment_digest'",
        ),
        (
            vec![
                "import",
                &target,
                path,
                "--revision",
                "1",
                "--reason",
                "Edit",
            ],
            r#"{"hosts":[{"labels":{"private":"x","\u0070rivate":"y"}}]}"#,
            "duplicate JSON object key",
        ),
        (
            vec!["update", &target, path],
            r#"{"name":"private","n\u0061me":"other"}"#,
            "duplicate JSON object key",
        ),
        (
            vec!["start", &target, "--plan", path],
            r#"{"scope":{"when":{"private":[],"priv\u0061te":[]}}}"#,
            "duplicate JSON object key",
        ),
        (
            vec![
                "import",
                &target,
                path,
                "--revision",
                "1",
                "--reason",
                "Edit",
            ],
            "[]",
            "expected a JSON object",
        ),
    ] {
        std::fs::write(file.path(), input).unwrap();
        let output = cli(&url).args(args).output().await.unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
        assert!(!error.contains("private"));
    }
}

#[tokio::test]
async fn metadata_updates_and_saved_plans_cannot_supply_implicit_mutation_fields() {
    let target = Uuid::new_v4().to_string();
    let (url, requests) = server([ok("{}")]).await;
    let file = tempfile::NamedTempFile::new().unwrap();
    let path = file.path().to_str().unwrap();
    for (args, body, expected) in [
        (
            vec!["update", &target, path],
            serde_json::json!({"name":"demo","revision":3}),
            "missing field",
        ),
        (
            vec!["start", &target, "--plan", path],
            serde_json::json!({"target_id":target,"digest":"reviewed"}),
            "missing field 'scope'",
        ),
        (
            vec!["start", &target, "--plan", path],
            serde_json::json!({"target_id":target,"digest":"reviewed","scope":[]}),
            "scope to be a JSON object",
        ),
        (
            vec!["start", &target, "--plan", path],
            serde_json::json!({"target_id":target,"digest":"reviewed","scope":{"slice":[1,2]}}),
            "scope.slice to be a JSON object",
        ),
        (
            vec!["start", &target, "--plan", path],
            serde_json::json!({"target_id":target,"digest":"reviewed","scope":{"slice":{"number":1}}}),
            "configuration slices start at 1",
        ),
    ] {
        std::fs::write(file.path(), body.to_string()).unwrap();
        let output = cli(&url).args(args).output().await.unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr).unwrap().contains(expected));
    }
    let complete = serde_json::json!({"name":"demo","revision":3,"source":"source","source_revision":"v1","description":"","archived":false});
    std::fs::write(file.path(), complete.to_string()).unwrap();
    let result = cli(&url)
        .args(["update", &target, path])
        .output()
        .await
        .unwrap();
    assert!(result.status.success());
    let posted: serde_json::Value = serde_json::from_str(&requests.await.unwrap()[0].body).unwrap();
    assert_eq!(posted, complete);
}
