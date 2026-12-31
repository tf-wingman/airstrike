//! Opt-in database tests. Use a disposable SQLx database and synthetic Git
//! repositories. Starting these tests never needs an agent or a real project.

use crate::{
    App,
    api_tests::{ok, send},
    routes,
};
use airstrike_repo::{Change, Repo};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{fs, time::Duration};
use tower::ServiceExt;
use uuid::Uuid;

struct Fixture {
    _dir: tempfile::TempDir,
    app: App,
    router: Router,
    repo: Repo,
    project: Uuid,
    root: String,
}

impl Fixture {
    async fn new(db: PgPool, tests: &[Change]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir(&root).unwrap();
        let mut app = App::fixture(&root, db).await.unwrap();
        app.targets.push(airstrike_executor::Target {
            id: "device".into(),
            build: "viewer-v2".into(),
            runners: vec![],
            capabilities: vec![],
            resources: vec![],
        });
        let router = routes().with_state(app.clone());
        let product=ok(&router,"POST","/api/projects",json!({
            "name":"Viewer","source":"","tests":dir.path().join("tests"),
            "inputs":[{"kind":"application","location":"viewer","description":"View a record"}],
            "include":[],"exclude":[],"inspect_tests":false,"notes":"","targets":["local","device"],
            "budget":{"max_cases":10,"max_agent_turns":1,"parallel":1,"timeout_secs":60,"runner_secs":30,"max_bytes":1048576}
        })).await;
        let project: Uuid = serde_json::from_value(product["id"].clone()).unwrap();
        let repo = app.project(project).await.unwrap().repo;
        repo.commit(&repo.head().unwrap(), "Tester", "Add examples", tests)
            .unwrap();
        Self {
            _dir: dir,
            app,
            router,
            repo,
            project,
            root: format!("/api/projects/{project}"),
        }
    }
    fn selection(&self) -> Value {
        json!({"request_id":Uuid::new_v4(),"base":self.repo.head().unwrap(),
            "purpose":"pr","targets":["local"],"selected":[{"case_id":"read","variant_id":"default"}]})
    }
    async fn get(&self, path: &str) -> Value {
        ok(
            &self.router,
            "GET",
            &format!("{}{path}", self.root),
            Value::Null,
        )
        .await
    }
    async fn post(&self, path: &str, input: Value) -> Value {
        ok(&self.router, "POST", &format!("{}{path}", self.root), input).await
    }
    async fn file(&self, path: &str) -> (StatusCode, Vec<u8>) {
        let req = Request::builder()
            .uri(format!("{}{path}", self.root))
            .body(Body::empty())
            .unwrap();
        let response = self.router.clone().oneshot(req).await.unwrap();
        (
            response.status(),
            to_bytes(response.into_body(), 4 * 1024 * 1024)
                .await
                .unwrap()
                .to_vec(),
        )
    }
    async fn done(&self, path: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let run = self.get(path).await;
                if !matches!(
                    run["status"].as_str(),
                    Some("running" | "queued" | "stopping" | "paused")
                ) {
                    assert_ne!(run["status"], "failed", "{}", run["error"]);
                    return run;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap()
    }

    // Model a saved report from an earlier server without changing the
    // checkpoint or the native evidence available for reinterpretation.
    async fn previous_parser(&self, id: &str) {
        sqlx::query("UPDATE execution.report SET parser_revision='previous' WHERE run_id=$1 AND generation=1")
            .bind(Uuid::parse_str(id).unwrap())
            .execute(&self.app.db)
            .await
            .unwrap();
    }
}

fn case(manual: bool) -> Change {
    Change::write("cases/read.json", description(manual).to_string())
}

fn description(manual: bool) -> Value {
    let mut item = json!({
        "schema_version":1,"id":"read","revision":1,"title":"Read","suite_id":"viewer",
        "variants":[{"id":"default"}],
        "steps":[{"id":"read","action":"Read the saved value.","checks":[
            {"id":"value","observed":"Value","comparison":"eq","expected":42,"evidence":"The result"}
        ]}]
    });
    if manual {
        item["implementation"] = json!("manual");
        item["steps"][0]["checks"][0]["manual_by"] = json!("Reviewer");
    }
    item
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn a_manual_rule_uses_the_pinned_value_even_after_the_file_changes(db: PgPool) {
    let mut item = description(true);
    item["rules"] = json!({"page":"v1"});
    item["steps"][0]["checks"][0]["expected"] = json!({"$rule":"page"});
    let rule = |version: &str, expected: u32| {
        Change::write(
            "fixtures/rules/page.json",
            json!({"id":"page","version":version,"expected":expected}).to_string(),
        )
    };
    let f = Fixture::new(
        db,
        &[
            Change::write("cases/read.json", item.to_string()),
            rule("v1", 42),
        ],
    )
    .await;
    let start = f.post("/runs", f.selection()).await;
    let path = format!("/runs/{}", start["id"].as_str().unwrap());
    let first = f.done(&path).await;
    assert_eq!(
        first["result"]["results"][0]["attempts"][0]["checks"][0]["expected"],
        42
    );

    f.repo
        .commit(
            &f.repo.head().unwrap(),
            "Tester",
            "Revise a rule",
            &[rule("v2", 43)],
        )
        .unwrap();
    let saved = f.post(&format!("{path}/observe"), json!({
        "generation":1,"case_id":"read","revision":1,"variant_id":"default","target":"local",
        "attempt":1,"check_id":"value","action":"Read the page","actual":42,
        "evidence":"Visible number","judgment":null
    })).await;
    assert_eq!(saved["counts"]["passed"], 1);

    let latest = f.post("/runs", f.selection()).await;
    let path = format!("/runs/{}", latest["id"].as_str().unwrap());
    let unresolved = f.done(&path).await;
    assert_eq!(unresolved["counts"]["passed"], 0);
    let (status, report) = f.file(&format!("{path}/files/report.md")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        String::from_utf8(report)
            .unwrap()
            .contains("unresolved rule")
    );
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn case_links_compare_the_viewed_setup_and_fixture_before_picking_a_run(db: PgPool) {
    let suite = |setup: &str| {
        let definition = json!({
            "schema_version":1,"id":"viewer","revision":1,"title":"Viewer","purpose":"Read a page",
            "boundary":"Local viewer","setup":setup,"case_ids":["read"]
        });
        Change::write("suites/viewer.json", definition.to_string())
    };
    let account = |role: &str| {
        Change::write(
            "fixtures/account.json",
            json!({
                "id":"account","version":"v1","role":role
            })
            .to_string(),
        )
    };
    let mut item = description(true);
    item["actor"] = json!("Reader");
    item["operation"] = json!("Read a page");
    item["fixtures"] = json!({"account":"v1"});
    let procedure = json!({
        "schema_version":1,"id":"view","revision":1,"title":"View","interface":"Device",
        "outcome":"Show the saved value.","setup":"Sign in.","cleanup":"Sign out.",
        "steps":[{"case_id":"read","revision":1,"variant_id":"default","step_id":"read",
            "before":"ready","after":"visible"}]
    });
    let f = Fixture::new(
        db,
        &[
            Change::write("cases/read.json", item.to_string()),
            Change::write("procedures/view.json", procedure.to_string()),
            suite("Sign in."),
            account("Viewer"),
        ],
    )
    .await;
    let links = "/case-results?case_id=read&revision=1";
    let journey = "/case-results?case_id=journey.view&revision=1";
    let original = f.repo.head().unwrap();
    let mut selection = f.selection();
    selection["selected"] = json!([
        {"case_id":"read","variant_id":"default"},
        {"case_id":"journey.view","variant_id":"default"}
    ]);
    let first = f.post("/runs", selection).await;
    let first_id = first["id"].as_str().unwrap();
    let detail = f.done(&format!("/runs/{first_id}")).await;
    assert_eq!(
        detail["case_titles"],
        json!({"read":"Read","journey.view":"View"})
    );
    assert!(f.get("/runs").await[0].get("case_titles").is_none());
    let observed = json!({
        "generation":1,"case_id":"read","revision":1,"variant_id":"default","target":"local",
        "attempt":1,"check_id":"value","action":"Read the page","actual":42,
        "evidence":"Visible number","judgment":null
    });
    let saved = f.post(&format!("/runs/{first_id}/observe"), observed).await;
    assert_eq!(saved["counts"]["passed"], 1);
    assert_eq!(f.get(links).await[0]["matches_design"], true);
    assert_eq!(f.get(journey).await[0]["matches_design"], true);

    let changed = f
        .repo
        .commit(
            &original,
            "Editor",
            "Change the shared setup",
            &[suite("Browse offline.")],
        )
        .unwrap();
    let stale = f.get(links).await;
    assert_eq!(stale[0]["run_id"], first_id);
    assert_eq!(stale[0]["matches_design"], false);
    assert_eq!(f.get(journey).await[0]["matches_design"], false);
    let second = f.post("/runs", f.selection()).await;
    assert_eq!(second["case_titles"], json!({"read":"Read"}));
    let second_id = second["id"].as_str().unwrap();
    f.done(&format!("/runs/{second_id}")).await;
    let current = f.get(links).await;
    assert_eq!(current[0]["run_id"], second_id);
    assert_eq!(current[0]["matches_design"], true);
    let historic = f.get(&format!("{links}&test_revision={original}")).await;
    assert_eq!(historic[0]["run_id"], first_id);
    assert_eq!(historic[0]["matches_design"], true);
    assert_eq!(historic[0]["outcome"], "passed");

    let different = f
        .repo
        .commit(
            &changed,
            "Editor",
            "Reuse the fixture version",
            &[account("Editor")],
        )
        .unwrap();
    let stale = f.get(links).await;
    assert_eq!(stale[0]["run_id"], second_id);
    assert_eq!(stale[0]["matches_design"], false);
    f.repo
        .commit(
            &different,
            "Editor",
            "Restore the original design",
            &[
                suite("Sign in."),
                account("Viewer"),
                Change::write("tests/unrelated.py", "# unrelated"),
            ],
        )
        .unwrap();
    let restored = f.get(links).await;
    assert_eq!(restored[0]["run_id"], first_id);
    assert_eq!(restored[0]["matches_design"], true);

    // Simulate an earlier installation without stored design fingerprints.
    sqlx::query("UPDATE execution.run SET frozen=frozen-'design_digests' WHERE id=$1")
        .bind(Uuid::parse_str(first_id).unwrap())
        .execute(&f.app.db)
        .await
        .unwrap();
    assert_eq!(f.get(links).await[0]["matches_design"], false);
    let historic = f.get(&format!("{links}&test_revision={original}")).await;
    assert_eq!(historic[0]["run_id"], first_id);
    assert_eq!(historic[0]["matches_design"], true);
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn manual_evidence_updates_the_report_but_never_the_design(db: PgPool) {
    let f = Fixture::new(db, &[case(true)]).await;
    let body = f.selection();
    let mut denied = body.clone();
    denied["targets"] = json!(["unknown"]);
    assert_eq!(
        send(&f.router, "POST", &format!("{}/runs", f.root), denied)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let start = f.post("/runs", body.clone()).await;
    let id = start["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    let before = f.done(&path).await;
    assert_eq!(before["generation"], 1);
    assert_eq!(before["counts"]["unverified"], 1, "{before}");
    let retry = format!("{}{path}/control", f.root);
    // A pending manual sheet has no completed attempt to repeat.
    assert_eq!(before["retry_candidate"], false);
    assert!(before.get("reparse_revision").is_none());
    let (status, _) = send(
        &f.router,
        "POST",
        &retry,
        json!({"action":"reparse","generation":1}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(f.get(&path).await["status"], "completed");
    let (status, _) = send(
        &f.router,
        "POST",
        &retry,
        json!({"action":"retry","generation":1}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(f.get(&path).await["generation"], 1);
    assert_eq!(f.post("/runs", body.clone()).await["id"], id);
    let mut changed = body.clone();
    changed["purpose"] = json!("release");
    assert_eq!(
        send(&f.router, "POST", &format!("{}/runs", f.root), changed)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let observe = format!("{path}/observe");
    let input = json!({"generation":1,"case_id":"read","revision":1,"variant_id":"default",
        "target":"local","attempt":1,"check_id":"value","action":"Read the first page",
        "actual":42,"evidence":"Visible page","judgment":null});
    let saved = f.post(&observe, input.clone()).await;
    assert_eq!(saved["generation"], 2);
    assert_eq!(saved["counts"]["passed"], 1);
    let (status, _) = send(
        &f.router,
        "POST",
        &retry,
        json!({"action":"retry","generation":2}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(f.get(&path).await["generation"], 2);
    let check = &saved["result"]["results"][0]["attempts"][0]["checks"][0];
    assert_eq!(check["manual"]["observer"], f.app.user);
    assert_eq!(
        send(&f.router, "POST", &format!("{}{observe}", f.root), input)
            .await
            .0,
        StatusCode::CONFLICT
    );

    let summary = f.get("/case-results?case_id=read&revision=1").await;
    assert_eq!(summary[0]["run_id"], id);
    assert_eq!(summary[0]["outcome"], "passed");
    assert_eq!(f.get("/runs").await.as_array().unwrap().len(), 1);
    let run_id = Uuid::parse_str(id).unwrap();
    let context = super::maintenance_context(&f.app, f.project, run_id)
        .await
        .unwrap();
    assert_eq!(context["current"]["generation"], saved["generation"]);
    assert!(!context.to_string().contains("Visible page"));
    let out = f.repo.output_dir(id).unwrap();
    let report = fs::read(out.join("v2/report.html")).unwrap();
    assert_ne!(report, fs::read(out.join("report.html")).unwrap());
    fs::remove_file(out.join("v2/report.html")).unwrap();
    let (status, bytes) = f.file(&format!("{path}/files/v2/report.html")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, report);
    assert_eq!(fs::read(out.join("v2/report.html")).unwrap(), report);
    assert_eq!(
        f.file(&format!("{path}/file?path=.executor/checkpoint.json"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let mut other = f.app.clone();
    other.account_id = Uuid::now_v7();
    assert_eq!(
        send(
            &routes().with_state(other),
            "GET",
            &format!("{}{path}", f.root),
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(f.repo.head().unwrap(), body["base"]);
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn manual_batch_saves_one_report_or_leaves_every_observation_pending(db: PgPool) {
    let f = Fixture::new(db, &[case(true)]).await;
    let mut request = f.selection();
    request["targets"] = json!(["local", "device"]);
    let start = f.post("/runs", request).await;
    let id = start["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    let before = f.done(&path).await;
    assert_eq!(before["counts"]["unverified"], 2);
    let out = f.repo.output_dir(id).unwrap();
    let checkpoint = out.join(".executor/checkpoint.json");
    let original = fs::read(&checkpoint).unwrap();
    let report = fs::read(out.join("report.md")).unwrap();
    let endpoint = format!("{path}/observe");
    let item = |target: &str, value: u32| {
        json!({
            "case_id":"read","revision":1,"variant_id":"default","target":target,
            "attempt":1,"check_id":"value","action":"Read the page",
            "actual":value,"evidence":"Visible page","judgment":null
        })
    };
    let batch = |second| json!({"generation":1,"observations":[item("local",42),second]});
    let status = |body| async {
        send(&f.router, "POST", &format!("{}{endpoint}", f.root), body)
            .await
            .0
    };
    let mut stale = item("device", 43);
    stale["revision"] = json!(2);
    for invalid in [item("local", 43), stale] {
        assert_eq!(status(batch(invalid)).await, StatusCode::BAD_REQUEST);
        assert_eq!(fs::read(&checkpoint).unwrap(), original);
        assert_eq!(f.get(&path).await["generation"], 1);
    }
    let input = batch(item("device", 43));
    let saved = f.post(&endpoint, input.clone()).await;
    assert_eq!(saved["generation"], 2);
    assert_eq!(saved["counts"]["passed"], 1);
    assert_eq!(saved["counts"]["failed"], 1);
    for row in saved["result"]["results"].as_array().unwrap() {
        let entry = &row["attempts"][0]["checks"][0]["manual"];
        assert_eq!(entry["observer"], f.app.user);
        assert_eq!(entry["target"], row["target"]);
        assert!(entry["time"].is_string());
    }
    assert_eq!(status(input).await, StatusCode::CONFLICT);
    assert_eq!(fs::read(out.join("report.md")).unwrap(), report);
    assert!(out.join("v2/report.md").is_file());
    assert!(!out.join("v3").exists());
}

fn automated(script: &str) -> Vec<Change> {
    vec![
        case(false),
        Change::write("suites/viewer.json",json!({
            "schema_version":1,"id":"viewer","revision":1,"title":"Viewer","purpose":"Read a page",
            "boundary":"Local viewer","setup":"Open the sample.","case_ids":["read"]
        }).to_string()),
        Change::write("profiles/probe.json",json!({
            "schema_version":1,"id":"probe","runner":"pytest","args":["tests/test_probe.py"]
        }).to_string()),
        Change::write("bindings/probe.json",json!([{
            "profile_id":"probe","case_id":"read","revision":1,"variant_id":"default",
            "native_id":"tests/test_probe.py::test_value","check_ids":["value"]
        }]).to_string()),
        Change::write("tests/test_probe.py",script),
    ]
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn budgets_govern_execution_but_target_access_also_applies_to_review(db: PgPool) {
    let mut other = description(true);
    other["id"] = json!("other");
    let f = Fixture::new(
        db,
        &[
            case(true),
            Change::write("cases/other.json", other.to_string()),
        ],
    )
    .await;
    let mut selection = f.selection();
    selection["selected"]
        .as_array_mut()
        .unwrap()
        .push(json!({"case_id":"other","variant_id":"default"}));
    let run = f.post("/runs", selection).await;
    let path = format!("/runs/{}", run["id"].as_str().unwrap());
    f.done(&path).await;
    let review = format!("{path}/review?generation=1");
    let original = f.get(&review).await;
    assert_eq!(original["counts"]["cases"], 2);

    let mut settings = f.app.project(f.project).await.unwrap().settings;
    settings.budget.timeout_secs = 10;
    settings.budget.parallel = 2;
    settings.budget.runner_secs = 15;
    settings.budget.max_cases = 1;
    ok(&f.router, "PUT", &f.root, json!(settings)).await;
    assert_eq!(f.get(&review).await, original);
    let retry = format!("{}{path}/control", f.root);
    let command = json!({"action":"retry","generation":1});
    assert_eq!(
        send(&f.router, "POST", &retry, command.clone()).await.0,
        StatusCode::BAD_REQUEST
    );
    settings.budget.max_cases = 10;
    ok(&f.router, "PUT", &f.root, json!(settings)).await;
    assert_eq!(
        send(&f.router, "POST", &retry, command).await.0,
        StatusCode::CONFLICT
    );
    settings.targets.retain(|id| id != "local");
    ok(&f.router, "PUT", &f.root, json!(settings)).await;
    assert_eq!(f.file(&review).await.0, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn a_manual_target_records_its_own_build_and_never_dispatches_a_runner(db: PgPool) {
    let f = Fixture::new(db, &[case(true)]).await;
    let mut request = f.selection();
    request["targets"] = json!(["device"]);
    let start = f.post("/runs", request).await;
    let path = format!("/runs/{}", start["id"].as_str().unwrap());
    let pending = f.done(&path).await;
    assert_eq!(pending["targets"][0]["build"], "viewer-v2");
    assert_eq!(pending["counts"]["unverified"], 1);
    f.previous_parser(start["id"].as_str().unwrap()).await;
    let observed = f.post(&format!("{path}/observe"), json!({
        "generation":1,"case_id":"read","revision":1,"variant_id":"default","target":"device",
        "attempt":1,"check_id":"value","action":"Read the page","actual":42,
        "evidence":"Visible number","judgment":null
    })).await;
    assert_eq!(observed["counts"]["passed"], 1);
    assert_eq!(observed["result"]["results"][0]["target"], "device");
    assert_eq!(observed["result"]["results"][0]["build"], "viewer-v2");
    assert_eq!(
        f.get(&format!("{path}/review?generation=2")).await["counts"]["passed"],
        1
    );

    f.repo
        .commit(
            &f.repo.head().unwrap(),
            "Editor",
            "Replace manual procedure with a native test",
            &automated("def test_value(): raise AssertionError()"),
        )
        .unwrap();
    let mut request = f.selection();
    request["targets"] = json!(["device"]);
    let start = f.post("/runs", request).await;
    let path = format!("/runs/{}", start["id"].as_str().unwrap());
    let blocked = f.done(&path).await;
    assert_eq!(blocked["counts"]["blocked"], 1);
    assert_eq!(blocked["counts"]["started"], 0);
    assert_eq!(blocked["result"]["runner_ms"], 0);
}

#[cfg(target_os = "linux")]
async fn release_fixture(db: PgPool, mixed: bool) -> Fixture {
    use airstrike_planner::{Obligation, SCOPE_PATH, inputs_digest};

    let mut files = automated(
        r#"
import json, os
def test_value(request):
    with open(os.environ["AIRSTRIKE_EVENTS"],"a") as stream:
        print(json.dumps(dict(native_id=request.node.nodeid, step_id="read",
              check_id="value", actual=42, outcome="passed")), file=stream)
"#,
    );
    let mut item = description(false);
    let details = json!({
        "actor":"Reader","operation":"Read","boundary":"Viewer","setup":"Open","cleanup":"Close",
        "method":"example","implementation":"direct","guarantee":"Read the saved page.",
        "risk":"Stale value","basis":"User guide","obligation_ids":["saved"],"failure_check":"value"
    });
    item.as_object_mut()
        .unwrap()
        .extend(details.as_object().unwrap().clone());
    let mut checks = vec!["value"];
    if mixed {
        item["steps"][0]["checks"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":"visual","observed":"Visible number","comparison":"eq","expected":42,
                "manual_by":"Reviewer","evidence":"Read the displayed number"
            }));
        checks.push("visual");
    }
    files[0] = Change::write("cases/read.json", item.to_string());
    let plan = json!({
        "schema_version":1,"catalog_version":airstrike_methods::VERSION,
        "source_revision":"","test_revision":"base",
        "inputs_sha256":inputs_digest(&json!([
            {"kind":"application","location":"viewer","description":"View a record"}
        ])),
        "budget":{"max_cases":10,"runner_secs":30,"estimated_secs":1,"unpriced":0},
        "obligations":[Obligation { id:"saved".into(), method:"example".into(),
            implementation:"direct".into(), decision:"include".into(),
            selected:true, required:true, ..Default::default() }],
        "selected":["saved"],"required_obligations":["saved"],"gaps":[]
    });
    files.push(Change::write(SCOPE_PATH, plan.to_string()));
    let f = Fixture::new(db, &files).await;
    f.post(
        "/links",
        json!({
            "base":f.repo.head().unwrap(),"case_id":"read","revision":1,
            "links":[{"obligation_id":"saved","variant_ids":["default"],"check_ids":checks}]
        }),
    )
    .await;
    f
}

#[cfg(target_os = "linux")]
async fn independent_manual_fixture(db: PgPool) -> Fixture {
    use airstrike_planner::SCOPE_PATH;
    let f = release_fixture(db, false).await;
    let head = f.repo.head().unwrap();
    let read = |path: &str| -> Value {
        serde_json::from_slice(&f.repo.read(&head, path).unwrap()).unwrap()
    };
    let mut suite = read("suites/viewer.json");
    suite["case_ids"] = json!(["read", "visual"]);
    let mut item = read("cases/read.json");
    item["id"] = json!("visual");
    item["obligation_ids"] = json!(["visible"]);
    item["implementation"] = json!("manual");
    item["steps"][0]["checks"][0]["manual_by"] = json!("Reviewer");
    let mut plan = read(SCOPE_PATH);
    let mut added = plan["obligations"][0].clone();
    added["id"] = json!("visible");
    added["implementation"] = json!("manual");
    plan["obligations"].as_array_mut().unwrap().push(added);
    plan["selected"] = json!(["saved", "visible"]);
    plan["required_obligations"] = plan["selected"].clone();
    let base = f
        .repo
        .commit(
            &head,
            "Tester",
            "Add a separate manual case",
            &[
                Change::write("cases/visual.json", item.to_string()),
                Change::write("suites/viewer.json", suite.to_string()),
                Change::write(SCOPE_PATH, plan.to_string()),
            ],
        )
        .unwrap();
    f.post(
        "/links",
        json!({
            "base":base,"case_id":"visual","revision":1,
            "links":[{"obligation_id":"visible","variant_ids":["default"],"check_ids":["value"]}]
        }),
    )
    .await;
    for case in ["read", "visual"] {
        f.post(
            "/acceptance",
            json!({
                "base":f.repo.head().unwrap(),"case_id":case,"revision":1
            }),
        )
        .await;
    }
    f
}

#[cfg(target_os = "linux")]
// Model a missed JUnit verdict in the first report and its checkpoint.
// The real worker files and their digests are still available for reparse.
async fn missed_verdict(
    db: &PgPool,
    run_id: Uuid,
    checkpoint: &std::path::Path,
    mut prior: Value,
) -> Value {
    let mut state: Value = serde_json::from_slice(&fs::read(checkpoint).unwrap()).unwrap();
    let row = &mut prior["results"][0];
    assert_eq!(row["case_id"], "read");
    assert_eq!(row["outcome"], "passed");
    row["outcome"] = json!("unverified");
    let attempt = &mut row["attempts"][0];
    attempt["native_attempt"] = json!(0);
    attempt["native_outcome"] = Value::Null;
    attempt["started"] = json!(false);
    attempt["outcome"] = json!("unverified");
    attempt["checks"][0]["outcome"] = json!("unverified");
    attempt["checks"][0]
        .as_object_mut()
        .unwrap()
        .remove("actual");
    prior["issues"] = json!(["local / probe / Execute / No native result"]);
    state["run"]["results"] = prior["results"].clone();
    state["run"]["issues"] = prior["issues"].clone();
    fs::write(checkpoint, serde_json::to_vec(&state).unwrap()).unwrap();
    sqlx::query("UPDATE execution.report SET result=$2, parser_revision='previous' WHERE run_id=$1 AND generation=1")
        .bind(run_id).bind(&prior).execute(db).await.unwrap();
    sqlx::query("UPDATE execution.run SET frozen=jsonb_set(frozen,'{parser_revision}',to_jsonb('previous'::text)) WHERE id=$1")
        .bind(run_id).execute(db).await.unwrap();
    prior
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn reparse_and_independent_manual_observation_preserve_both_results(db: PgPool) {
    let f = independent_manual_fixture(db).await;
    for (manual_first, interrupt) in [(true, false), (false, false), (false, true)] {
        let mut selection = f.selection();
        selection["selected"]
            .as_array_mut()
            .unwrap()
            .push(json!({"case_id":"visual","variant_id":"default"}));
        let run = f.post("/runs", selection).await;
        let id = run["id"].as_str().unwrap();
        let path = format!("/runs/{id}");
        let control = format!("{path}/control");
        let original = f.done(&path).await;
        assert_eq!(original["counts"]["required_gaps"], 1, "{original}");
        let checkpoint = f
            .repo
            .output_dir(id)
            .unwrap()
            .join(".executor/checkpoint.json");
        let run_id = Uuid::parse_str(id).unwrap();
        let prior =
            missed_verdict(&f.app.db, run_id, &checkpoint, original["result"].clone()).await;
        let before = fs::read(&checkpoint).unwrap();
        let endpoint = format!("{path}/observe");
        let entry = json!({"case_id":"visual","revision":1,"variant_id":"default","target":"local",
            "attempt":1,"check_id":"value","action":"Read the page","actual":42,"evidence":"Visible number"});
        let mut input = entry.clone();
        input["generation"] = json!(if manual_first { 1 } else { 2 });
        let parse = json!({"action":"reparse","generation":if manual_first { 2 } else { 1 }});
        let middle = if manual_first {
            f.post(&endpoint, input.clone()).await
        } else {
            f.post(&control, parse.clone()).await
        };
        assert_eq!(middle["counts"]["passed"], 1);
        assert_eq!(middle["counts"]["required_gaps"], 1);
        let saved = if manual_first {
            f.post(&control, parse).await
        } else if interrupt {
            // Force a report failure after the executor saved the observation.
            sqlx::query("ALTER TABLE execution.report ADD CONSTRAINT fail_save CHECK(generation<>3) NOT VALID")
                .execute(&f.app.db).await.unwrap();
            let (status, _) =
                send(&f.router, "POST", &format!("{}{endpoint}", f.root), input).await;
            assert!(status.is_client_error());
            assert_eq!(f.get(&path).await["status"], "failed");
            sqlx::query("ALTER TABLE execution.report DROP CONSTRAINT fail_save")
                .execute(&f.app.db)
                .await
                .unwrap();
            f.post(&control, json!({"action":"recover","generation":2}))
                .await;
            f.done(&path).await
        } else {
            // A batch that also touches the changed assignment still conflicts.
            let mut changed = entry.clone();
            changed["case_id"] = json!("read");
            let batch = json!({"generation":2,"observations":[entry,changed]});
            let (status, _) =
                send(&f.router, "POST", &format!("{}{endpoint}", f.root), batch).await;
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(fs::read(&checkpoint).unwrap(), before);
            f.post(&endpoint, input).await
        };
        assert_eq!(saved["generation"], 3);
        assert_eq!(
            saved["parser_revision"],
            airstrike_executor::PARSER_REVISION
        );
        assert_eq!(saved["counts"]["passed"], 2);
        assert_eq!(saved["counts"]["required_gaps"], 0);
        assert_eq!(saved["result"]["issues"], original["result"]["issues"]);
        assert_eq!(
            saved["result"]["results"][0],
            original["result"]["results"][0]
        );
        assert_eq!(
            saved["result"]["results"][1]["attempts"][0]["checks"][0]["manual"]["observer"],
            f.app.user
        );
        let reports: Vec<sqlx::types::Json<Value>> = sqlx::query_scalar(
            "SELECT result FROM execution.report WHERE run_id=$1 ORDER BY generation",
        )
        .bind(run_id)
        .fetch_all(&f.app.db)
        .await
        .unwrap();
        assert_eq!(reports.len(), 3);
        assert_eq!(reports[0].0, prior);
        assert_eq!(reports[1].0, middle["result"]);
        assert_eq!(reports[2].0, saved["result"]);
    }
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn carried_native_attempts_need_an_actual_reparse_for_release(db: PgPool) {
    let f = release_fixture(db, true).await;
    f.post(
        "/acceptance",
        json!({"base":f.repo.head().unwrap(),"case_id":"read","revision":1}),
    )
    .await;
    for actual in [42, 43] {
        let run = f.post("/runs", f.selection()).await;
        let id = run["id"].as_str().unwrap();
        let path = format!("/runs/{id}");
        let control = format!("{path}/control");
        let before = f.done(&path).await;
        assert_eq!(before["counts"]["unverified"], 1, "{before}");
        f.previous_parser(id).await;
        let observed = f.post(&format!("{path}/observe"), json!({
            "generation":1,"case_id":"read","revision":1,"variant_id":"default","target":"local",
            "attempt":1,"check_id":"visual","action":"Read the page","actual":actual,
            "evidence":"Visible number","judgment":null
        })).await;
        assert_eq!(observed["parser_revision"], "previous");
        assert_eq!(
            observed["reparse_revision"],
            airstrike_executor::PARSER_REVISION
        );
        assert_eq!(observed["counts"]["passed"], usize::from(actual == 42));
        assert_eq!(observed["counts"]["required_gaps"], 1);
        let report = String::from_utf8(f.repo.read_output(id, "v2/report.md").unwrap()).unwrap();
        assert!(report.contains("Parser previous"));
        assert!(report.contains("Reparse the saved native evidence"));

        if actual == 42 {
            // Restore the saved checkpoint after an interrupted report write.
            sqlx::query("UPDATE execution.run SET status='failed' WHERE id=$1")
                .bind(Uuid::parse_str(id).unwrap())
                .execute(&f.app.db)
                .await
                .unwrap();
            f.post(&control, json!({"action":"recover","generation":2}))
                .await;
        } else {
            f.post(&control, json!({"action":"retry","generation":2}))
                .await;
        }
        let carried = f.done(&path).await;
        assert_eq!(carried["parser_revision"], "previous");
        assert_eq!(
            carried["counts"]["attempts"],
            if actual == 42 { 1 } else { 2 }
        );
        assert_eq!(
            f.file(&format!("{path}/review?generation=3")).await.0,
            StatusCode::CONFLICT
        );
        let reparsed = f
            .post(&control, json!({"action":"reparse","generation":3}))
            .await;
        assert_eq!(
            reparsed["parser_revision"],
            airstrike_executor::PARSER_REVISION
        );
        assert_eq!(reparsed["result"]["results"], carried["result"]["results"]);
        let review = f.get(&format!("{path}/review?generation=4")).await;
        assert_eq!(review["counts"]["required_gaps"], usize::from(actual != 42));
    }
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn review_a_draft_pass_against_its_original_snapshot_and_later_acceptance(db: PgPool) {
    let f = release_fixture(db, false).await;
    let original = f.repo.head().unwrap();
    let run = f.post("/runs", f.selection()).await;
    let id = run["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    let review = format!("{path}/review?generation=1");
    let before = f.done(&path).await;
    let report = f.repo.read_output(id, "report.md").unwrap();
    assert_eq!(before["counts"]["passed"], 1, "{before}");
    assert_eq!(before["counts"]["required_gaps"], 1);
    assert_eq!(f.get(&review).await["counts"]["required_gaps"], 1);
    assert_eq!(
        f.file(&format!("{path}/review?generation=2")).await.0,
        StatusCode::CONFLICT
    );

    // Accepting a different setup with the same numeric revision grants no credit.
    let mut suite: Value =
        serde_json::from_slice(&f.repo.read(&original, "suites/viewer.json").unwrap()).unwrap();
    suite["setup"] = json!("Read offline.");
    let head = f
        .repo
        .commit(
            &original,
            "Tester",
            "Change the setup",
            &[Change::write("suites/viewer.json", suite.to_string())],
        )
        .unwrap();
    f.post(
        "/acceptance",
        json!({"base":head,"case_id":"read","revision":1}),
    )
    .await;
    assert_eq!(f.get(&review).await["counts"]["required_gaps"], 1);
    f.post(
        "/acceptance",
        json!({"base":original,"case_id":"read","revision":1}),
    )
    .await;
    let verified = f.get(&review).await;
    assert_eq!(verified["counts"]["required_gaps"], 0, "{verified}");
    assert_eq!(verified["obligations"], json!({"saved":[]}));
    assert_eq!(verified["test_revision"], original);
    assert_eq!(verified["unavailable_count"], 0);
    assert_eq!(f.get(&path).await, before);
    assert_eq!(f.repo.read_output(id, "report.md").unwrap(), report);
    assert_eq!(f.repo.head().unwrap(), head);

    let mut changed = f.app.clone();
    changed
        .targets
        .iter_mut()
        .find(|t| t.id == "local")
        .unwrap()
        .build
        .push_str("-new");
    assert_eq!(
        send(
            &routes().with_state(changed),
            "GET",
            &format!("{}{review}", f.root),
            Value::Null
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let evidence = before["result"]["results"][0]["attempts"][0]["evidence"][0]
        .as_str()
        .unwrap();
    fs::write(f.repo.output_dir(id).unwrap().join(evidence), "altered").unwrap();
    let missing = f.get(&review).await;
    assert_eq!(missing["counts"]["passed"], 1);
    assert_eq!(missing["counts"]["required_gaps"], 1);
    assert_eq!(missing["unavailable_count"], 1);
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn retry_reparse_and_evidence_integrity(db: PgPool) {
    let f = Fixture::new(
        db,
        &automated(
            r#"
import json, os

def test_value(request):
    with open(os.environ["AIRSTRIKE_EVENTS"],"a") as stream:
        print(json.dumps(dict(native_id=request.node.nodeid, step_id="read",
              check_id="value", actual=43, outcome="failed")), file=stream)
    assert 43 == 42
"#,
        ),
    )
    .await;
    let request = f.selection();
    let run = f.post("/runs", request.clone()).await;
    let id = run["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    let control = format!("{path}/control");
    let original = f.done(&path).await;
    assert_eq!(original["counts"]["failed"], 1, "{original}");
    assert_eq!(original["retry_candidate"], true);
    assert_eq!(original["reparse_revision"], original["parser_revision"]);
    let attempt = &original["result"]["results"][0]["attempts"][0];
    assert_eq!(attempt["checks"][0]["actual"], 43);
    let raw = attempt["evidence"][0].as_str().unwrap();
    let file = format!("{path}/file?path={raw}");
    let (status, receipt) = f.file(&file).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        f.file(&format!("{path}/file?path=summary.html")).await.0,
        StatusCode::TEMPORARY_REDIRECT
    );

    let out = f.repo.output_dir(id).unwrap();
    let first_report = fs::read(out.join("report.md")).unwrap();
    let checkpoint = out.join(".executor/checkpoint.json");
    let original_state = fs::read(&checkpoint).unwrap();
    let parsed = f
        .post(&control, json!({"action":"reparse","generation":1}))
        .await;
    assert_eq!(parsed["generation"], 2);
    assert_eq!(parsed["result"]["results"], original["result"]["results"]);
    assert_eq!(fs::read(&checkpoint).unwrap(), original_state);
    assert!(
        fs::read_to_string(out.join("v2/log.md"))
            .unwrap()
            .contains("Reparsed saved evidence")
    );

    f.post(&control, json!({"action":"retry","generation":2}))
        .await;
    let retried = f.done(&path).await;
    assert_eq!(retried["generation"], 3);
    assert_eq!(retried["counts"]["attempts"], 2);
    assert_eq!(retried["result"]["results"][0]["attempts"][0], *attempt);
    assert_eq!(f.get("/case-results").await[0]["attempt"], 1);
    assert_eq!(fs::read(out.join("report.md")).unwrap(), first_report);
    assert_eq!(fs::read(out.join(raw)).unwrap(), receipt);

    let latest_state = fs::read(&checkpoint).unwrap();
    let latest_log = fs::read(out.join("v3/log.md")).unwrap();
    fs::remove_file(out.join("v3/log.md")).unwrap();
    let (status, restored) = f.file(&format!("{path}/file?path=log.md")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored, latest_log);
    assert_eq!(fs::read(out.join("v3/log.md")).unwrap(), latest_log);

    // The retry has a different event stream. It cannot replace a lost log
    // from an earlier interpretation, even if the earlier report still exists.
    fs::remove_file(out.join("v2/log.md")).unwrap();
    assert_eq!(
        f.file(&format!("{path}/files/v2/log.md")).await.0,
        StatusCode::NOT_FOUND
    );
    assert!(!out.join("v2/log.md").exists());
    fs::write(out.join(raw), "altered").unwrap();
    assert_eq!(f.file(&file).await.0, StatusCode::CONFLICT);
    assert!(
        f.get(&path).await["unavailable"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == raw)
    );
    let (status, _) = send(
        &f.router,
        "POST",
        &format!("{}{control}", f.root),
        json!({
            "action":"reparse","generation":3
        }),
    )
    .await;
    assert!(status.is_client_error());
    let unchanged = f.get(&path).await;
    assert_eq!(unchanged["generation"], 3);
    assert_eq!(unchanged["status"], "completed");
    assert_eq!(fs::read(checkpoint).unwrap(), latest_state);
    assert_eq!(f.repo.head().unwrap(), request["base"]);
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn stale_schedule_editor_cannot_reverse_a_pause_or_delete_an_edited_schedule(db: PgPool) {
    let f = Fixture::new(db, &[case(true)]).await;
    let mut selection = f.selection();
    selection.as_object_mut().unwrap().remove("base");
    selection.as_object_mut().unwrap().remove("request_id");
    let mut input = json!({
        "name":"Daily","selection":selection,"cron":"0 1 * * *","timezone":"UTC","enabled":true
    });
    let initial = f.post("/schedules", input.clone()).await;
    let path = |item: &Value| {
        format!(
            "{}/schedules/{}?updated_at={}",
            f.root,
            item["id"].as_str().unwrap(),
            item["updated_at"].as_str().unwrap(),
        )
    };
    let stale = path(&initial);
    let mut pause = input.clone();
    pause["enabled"] = json!(false);
    let paused = ok(&f.router, "PUT", &stale, pause).await;
    assert_ne!(paused["updated_at"], initial["updated_at"]);
    input["name"] = json!("Renamed");
    for (method, body) in [("PUT", input), ("DELETE", Value::Null)] {
        let (status, _) = send(&f.router, method, &stale, body).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
    assert_eq!(f.get("/schedules").await, json!([paused]));
    assert_eq!(paused["enabled"], false);
    assert!(paused["next_run"].is_null());
    ok(&f.router, "DELETE", &path(&paused), Value::Null).await;
    assert_eq!(f.get("/schedules").await, json!([]));
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn a_schedule_occurrence_is_claimed_once_even_after_a_restart(db: PgPool) {
    let f = Fixture::new(db, &[case(true)]).await;
    let mut selection = f.selection();
    selection.as_object_mut().unwrap().remove("base");
    selection.as_object_mut().unwrap().remove("request_id");
    let schedule=f.post("/schedules",json!({
        "name":"Nightly","selection":selection,"cron":"0 1 * * *","timezone":"UTC","enabled":true
    })).await;
    let sid = serde_json::from_value::<Uuid>(schedule["id"].clone()).unwrap();
    let due = sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
        "UPDATE scheduling.schedule SET next_run=now(),lease_until=now()+interval '5 minutes'
         WHERE id=$1 RETURNING next_run",
    )
    .bind(sid)
    .fetch_one(&f.app.db)
    .await
    .unwrap();
    let selection: super::Selection = serde_json::from_value(selection).unwrap();
    let revision = f
        .repo
        .commit(
            &f.repo.head().unwrap(),
            "Editor",
            "Remove an obsolete case",
            &[Change::delete("cases/read.json")],
        )
        .unwrap();
    for _ in 0..2 {
        super::start_scheduled(&f.app, f.project, selection.clone(), sid, "Nightly", due)
            .await
            .unwrap();
    }
    let runs = f.get("/runs").await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    let id = runs[0]["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    let first = f.done(&path).await;
    assert!(first["trigger"].as_str().unwrap().contains("Nightly"));
    assert_eq!(first["test_revision"], revision);
    assert_eq!(first["counts"]["blocked"], 1);
    assert_eq!(first["counts"]["started"], 0);

    // Model a server exit after the worker wrote its checkpoint.
    sqlx::query("UPDATE execution.run SET status='running' WHERE id=$1")
        .bind(Uuid::parse_str(id).unwrap())
        .execute(&f.app.db)
        .await
        .unwrap();
    super::start(f.app.clone()).await.unwrap();
    let interrupted = f.get(&path).await;
    assert_eq!(interrupted["status"], "interrupted");
    assert_eq!(interrupted["generation"], 1);
    f.post(
        &format!("{path}/control"),
        json!({"action":"recover","generation":1}),
    )
    .await;
    let recovered = f.done(&path).await;
    assert_eq!(recovered["generation"], 2);
    assert_eq!(recovered["result"], first["result"]);
    assert_eq!(f.get("/runs").await.as_array().unwrap().len(), 1);
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn a_run_claimed_during_shutdown_waits_for_explicit_recovery(db: PgPool) {
    let mut f = Fixture::new(db, &automated("def test_value(): pass")).await;
    // A previously accepted request can reach the worker registry after
    // the listener has closed. It must leave a recoverable checkpoint.
    f.app.drain_runs().await;
    let started = f.post("/runs", f.selection()).await;
    let path = format!("/runs/{}", started["id"].as_str().unwrap());
    let suspended = f.done(&path).await;
    assert_eq!(suspended["status"], "interrupted");
    assert_eq!(suspended["generation"], 0);
    assert!(suspended["result"].is_null());
    assert_eq!(suspended["progress"]["active"], json!([]));

    f.app.runs = Default::default();
    f.router = routes().with_state(f.app.clone());
    super::start(f.app.clone()).await.unwrap();
    assert_eq!(f.get(&path).await["status"], "interrupted");
    let recovery = f
        .post(
            &format!("{path}/control"),
            json!({"action":"recover","generation":0}),
        )
        .await;
    assert_eq!(recovery["error"], "");
    if recovery["status"] == "queued" {
        assert!(recovery["progress"].is_null());
    }
    let finished = f.done(&path).await;
    assert_eq!(finished["status"], "completed");
    assert_eq!(finished["counts"]["attempts"], 1);
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn recovery_preserves_a_stop_before_the_worker_received_it(db: PgPool) {
    let mut f = Fixture::new(db, &automated("def test_value(): pass")).await;
    f.app.drain_runs().await;
    let started = f.post("/runs", f.selection()).await;
    let id = started["id"].as_str().unwrap();
    let path = format!("/runs/{id}");
    assert_eq!(f.done(&path).await["status"], "interrupted");

    // The stop transaction committed. The server exited before the executor
    // could replace the initial checkpoint with a stopped one.
    let id = Uuid::parse_str(id).unwrap();
    sqlx::query("UPDATE execution.run SET status='stopping', stop_requested_at=now() WHERE id=$1")
        .bind(id)
        .execute(&f.app.db)
        .await
        .unwrap();
    f.app.runs = Default::default();
    f.router = routes().with_state(f.app.clone());
    super::start(f.app.clone()).await.unwrap();
    assert_eq!(f.get(&path).await["status"], "interrupted");
    f.post(
        &format!("{path}/control"),
        json!({"action":"recover","generation":0}),
    )
    .await;
    let stopped = f.done(&path).await;
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(stopped["counts"]["started"], 0);
    assert_eq!(stopped["counts"]["skipped"], 1);
    let cleared: bool =
        sqlx::query_scalar("SELECT stop_requested_at IS NULL FROM execution.run WHERE id=$1")
            .bind(id)
            .fetch_one(&f.app.db)
            .await
            .unwrap();
    assert!(cleared);
}

#[cfg(target_os = "linux")]
async fn start_and_wait_for_execution(f: &Fixture) -> String {
    let started = f.post("/runs", f.selection()).await;
    let path = format!("/runs/{}", started["id"].as_str().unwrap());
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            let run = f.get(&path).await;
            if run["progress"]["active"].as_array().is_some_and(|rows| {
                rows.iter()
                    .any(|r| r.as_str().is_some_and(|s| s.contains("Execute")))
            }) {
                break;
            }
            assert!(
                matches!(run["status"].as_str(), Some("queued" | "running")),
                "{run}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    path
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn shutdown_waits_for_the_last_native_result_and_report(db: PgPool) {
    let f = Fixture::new(
        db,
        &automated("import time\n\ndef test_value():\n    time.sleep(0.5)\n"),
    )
    .await;
    let path = start_and_wait_for_execution(&f).await;
    f.app.drain_runs().await;
    let run = f.get(&path).await;
    assert_eq!(run["status"], "completed");
    assert_eq!(run["generation"], 1);
    assert_eq!(run["counts"]["attempts"], 1);
    assert!(
        run["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "report.md")
    );
}

#[cfg(target_os = "linux")]
#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL, the Linux sandbox and pytest"]
async fn pause_resume_and_stop_preserve_interrupted_evidence(db: PgPool) {
    let f = Fixture::new(
        db,
        &automated("import time\n\ndef test_value():\n    time.sleep(15)\n"),
    )
    .await;
    let path = start_and_wait_for_execution(&f).await;
    let control = format!("{path}/control");
    for (action, status) in [("pause", "paused"), ("resume", "running")] {
        let run = f
            .post(&control, json!({"action":action,"generation":0}))
            .await;
        assert_eq!(run["status"], status);
    }
    f.post(&control, json!({"action":"stop","generation":0}))
        .await;
    let stopped = f.done(&path).await;
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(stopped["counts"]["passed"], 0);
    assert_eq!(stopped["counts"]["selected"], 1);
    assert_eq!(stopped["generation"], 1);
    assert!(
        stopped["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "log.md")
    );
}
