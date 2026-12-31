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
        let app = App::fixture(&root, db).await.unwrap();
        let router = routes().with_state(app.clone());
        let product=ok(&router,"POST","/api/projects",json!({
            "name":"Viewer","source":"","tests":dir.path().join("tests"),
            "inputs":[{"kind":"application","location":"viewer","description":"View a record"}],
            "include":[],"exclude":[],"inspect_tests":false,"notes":"","targets":["local"],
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
}

fn case(manual: bool) -> Change {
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
    Change::write("cases/read.json", item.to_string())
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
