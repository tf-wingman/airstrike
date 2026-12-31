//! These integration tests use a disposable database and local Git fixtures.
//! The only worker the tests start records that upstream test access is withheld.
use super::{
    proposal::Proposal,
    state::{Kind, Status},
    store,
};
use crate::{
    App,
    api_tests::{ok, send},
    routes,
};
use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
use uuid::Uuid;

async fn fixture(db: PgPool) -> (tempfile::TempDir, App, Router, Uuid) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir(&root).unwrap();
    let state = App::fixture(&root, db).await.unwrap();
    let router = routes().with_state(state.clone());
    ok(
        &router,
        "PATCH",
        "/api/profile",
        json!({"workflow":{
            "understand":false,"inspect":false,"scope":false,"describe":false,"implement":false
        }}),
    )
    .await;
    let product=ok(&router,"POST","/api/projects",json!({
        "name":"Reader", "source":"", "tests":dir.path().join("tests"),
        "inputs":[{"kind":"application","location":"reader","description":"Read a page"}],
        "include":[],"exclude":[],"inspect_tests":false,"targets":["local"],"notes":"",
        "budget":{"max_cases":4,"max_agent_turns":7,"parallel":2,"timeout_secs":30,"runner_secs":30,"max_bytes":4096}
    })).await;
    let id = serde_json::from_value(product["id"].clone()).unwrap();
    (dir, state, router, id)
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn an_exhausted_reassessment_keeps_the_plan_and_dependent_stages(db: PgPool) {
    let (_dir, state, router, project) = fixture(db).await;
    let path = format!("/api/projects/{project}/workflows");
    let created = ok(&router, "POST", &path, json!({})).await;
    let id: Uuid = serde_json::from_value(created["id"].clone()).unwrap();
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, id)
        .await
        .unwrap();
    for item in &mut flow.stages[..4] {
        item.status = Status::Completed;
        item.base = flow.base.clone();
        item.revision = flow.head.clone();
    }
    flow.turns = flow.budget.max_agent_turns as i32;
    flow.stages[0].spent = flow.turns;
    flow.stages[0].allowance = flow.turns;
    flow.stages[2].gaps.push("Unpriced case".into());
    flow.save(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();
    let before = ok(&router, "GET", &path, Value::Null).await;
    for action in ["retry", "changes"] {
        let request = json!({"action":action, "stage":"scope", "base":flow.head,
            "assignment_id":flow.stages[2].id,
            "instruction":if action == "changes" {"Review costs."} else {""}});
        let (status, response) =
            send(&router, "POST", &format!("{path}/{id}/control"), request).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            response.to_string().contains("No agent turns"),
            "{response}"
        );
        assert_eq!(before, ok(&router, "GET", &path, Value::Null).await);
    }
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn approval_starts_only_the_reviewed_assignment(db: PgPool) {
    let (_dir, state, router, project) = fixture(db).await;
    let root = format!("/api/projects/{project}");
    let path = format!("{root}/workflows");
    let request = json!({"request_id":Uuid::now_v7(),"instruction":"Only public operations."});
    let flow = ok(&router, "POST", &path, request.clone()).await;
    let retry = ok(&router, "POST", &path, request.clone()).await;
    assert_eq!(retry["id"], flow["id"]);
    assert_eq!(flow["status"], "waiting");
    assert_eq!(flow["stages"][0]["status"], "waiting");
    assert_eq!(flow["stages"][1]["status"], "waiting");
    let changed = json!({"request_id":request["request_id"],"instruction":"Different request."});
    assert_eq!(
        send(&router, "POST", &path, changed).await.0,
        StatusCode::CONFLICT
    );

    let detail = format!("{path}/{}", flow["id"].as_str().unwrap());
    let control = format!("{detail}/control");
    let approve = json!({"action":"approve","stage":"inspect","assignment_id":flow["stages"][1]["id"],"base":flow["head"]});
    let running = ok(&router, "POST", &control, approve.clone()).await;
    assert_eq!(running["stages"][1]["status"], "running");
    assert_eq!(
        send(&router, "POST", &control, approve).await.0,
        StatusCode::CONFLICT
    );
    let done = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let value = ok(&router, "GET", &detail, Value::Null).await;
            if value["status"] != "running" {
                break value;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(done["status"], "waiting", "{done}");
    assert_eq!(done["stages"][0]["status"], "waiting");
    assert_eq!(done["stages"][1]["status"], "completed");
    assert_eq!(done["stages"][2]["status"], "pending");
    assert_eq!(done["turns"], 0);
    assert_ne!(flow["head"], done["head"]);
    let plan = ok(&router, "GET", &format!("{root}/plan"), Value::Null).await;
    assert_eq!(plan["existing"]["access"], "withheld");
    let stale = json!({"action":"approve","stage":"understand","base":flow["head"]});
    assert_eq!(
        send(&router, "POST", &control, stale).await.0,
        StatusCode::CONFLICT
    );

    let count: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM execution.run WHERE project_id=$1)
              + (SELECT count(*) FROM review.acceptance WHERE project_id=$1)",
    )
    .bind(project)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(count, 0);
    ok(&router, "POST", &path, json!({})).await;
    let modify = json!({"action":"changes","stage":"inspect","instruction":"Review again."});
    assert_eq!(
        send(&router, "POST", &control, modify).await.0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn restart_recovers_git_commit_without_repeating_assignment(db: PgPool) {
    recover(db, false).await;
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn restore_missing_checkout_and_reconcile_before_retry(db: PgPool) {
    recover(db, true).await;
}

async fn recover(db: PgPool, missing: bool) {
    let (_dir, state, router, project) = fixture(db).await;
    let path = format!("/api/projects/{project}/workflows");
    let created = ok(&router, "POST", &path, json!({})).await;
    let id = serde_json::from_value(created["id"].clone()).unwrap();
    let saved_replies = super::checkpoints::open(&state, id, Kind::Understand).unwrap();
    let unfinished = super::checkpoints::open(&state, id, Kind::Inspect).unwrap();
    std::fs::write(unfinished.join("receipt"), "from earlier assignment").unwrap();
    let repo = state.project(project).await.unwrap().repo;
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, id)
        .await
        .unwrap();
    for item in &mut flow.stages[..2] {
        item.base = flow.head.clone();
        item.status = Status::Running;
    }
    let proposal = Proposal::prepare(
        &flow.stages[0],
        [
            (
                "inventories/software.json".into(),
                serde_json::to_string(&airstrike_discovery::Inventory::default()).unwrap(),
            ),
            (
                "analysis/assessment.json".into(),
                serde_json::to_string(&airstrike_assessment::Assessment {
                    schema_version: 1,
                    ..Default::default()
                })
                .unwrap(),
            ),
        ]
        .into(),
    )
    .unwrap();
    flow.stages[0].pending_write = Some(proposal.receipt);
    flow.save(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();

    // Simulate a crash between the Git transaction and its database acknowledgement.
    let saved = repo
        .commit_groups_if(&flow.head, "Analyst", &proposal.groups, &[])
        .unwrap();
    if missing {
        let away = repo.tests().with_file_name("unavailable");
        std::fs::rename(repo.tests(), &away).unwrap();
        super::start(state.clone()).await.unwrap();
        let history = ok(&router, "GET", &path, Value::Null).await;
        assert_eq!(history[0]["stages"][0]["status"], "failed");
        assert!(history[0]["stages"][0].get("pending_write").is_none());
        std::fs::rename(away, repo.tests()).unwrap();
        let retry = json!({"action":"retry","stage":"understand","base":saved,
            "assignment_id":flow.stages[0].id});
        ok(&router, "POST", &format!("{path}/{id}/control"), retry).await;
    }
    super::start(state.clone()).await.unwrap();
    super::start(state).await.unwrap();
    assert!(!saved_replies.exists());
    assert!(unfinished.join("receipt").exists());
    let recovered = ok(&router, "GET", &format!("{path}/{id}"), Value::Null).await;
    assert_eq!(recovered["head"], saved);
    assert_eq!(recovered["stages"][0]["status"], "completed");
    assert_eq!(recovered["stages"][1]["status"], "stopped");
    assert_eq!(recovered["stages"][2]["status"], "pending");
    assert_eq!(recovered["stages"][0]["attempt"], 1);
    assert_eq!(recovered["turns"], 0);
    assert_eq!(repo.head().unwrap(), saved);
    ok(&router, "POST", &path, json!({})).await;
    assert!(!unfinished.exists());
}

async fn submit_report(state: &App, project: Uuid, run: Uuid) {
    sqlx::query(
        "INSERT INTO execution.run
            (id,project_id,account_id,trigger_name,source_revision,test_revision,selection,frozen,status,generation)
         VALUES ($1,$2,$3,'test','','0123456789012345678901234567890123456789',$4,$5,'completed',1)",
    ).bind(run).bind(project).bind(state.account_id)
        .bind(json!({"purpose":"pr","targets":["local"],"selected":[{"case_id":"read","variant_id":"a"}]}))
        .bind(json!({"campaign":{"targets":[]},"meta":{},"template":{}}))
        .execute(&state.db).await.unwrap();
    sqlx::query(
        "INSERT INTO execution.report
           (run_id,generation,counts,result,summary_md,summary_html,report_md,report_html,parser_revision)
         VALUES ($1,1,'{}',$2,'','','','','test')",
    ).bind(run).bind(json!({"results":[],"events":[]})).execute(&state.db).await.unwrap();
    super::on_report(state, project, run).await.unwrap();
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn an_interrupted_writer_keeps_early_reports_for_automatic_review(db: PgPool) {
    let (_dir, state, router, project) = fixture(db).await;
    let path = format!("/api/projects/{project}/workflows");
    let created = ok(&router, "POST", &path, json!({})).await;
    let id = serde_json::from_value(created["id"].clone()).unwrap();
    let mut profile = state.profile().await.unwrap();
    profile.workflow.insert("maintain".into(), true);
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, id)
        .await
        .unwrap();
    for stage in &mut flow.stages[..4] {
        stage.finish(Status::Completed, "Saved.");
    }
    flow.stages[4].status = Status::Running;
    flow.save(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();

    let run = Uuid::now_v7();
    submit_report(&state, project, run).await;
    let mut tx = store::lock(&state, project).await.unwrap();
    flow.stages[4].finish(Status::Stopped, "Interrupted.");
    flow.save(&mut tx, None).await.unwrap();
    let writer = flow
        .reopen(&mut tx, &profile, Kind::Implement, "")
        .await
        .unwrap();
    assert_eq!(writer, [flow.stages[4].id]);
    assert_eq!(flow.stages[4].attempt, 2);
    assert_eq!(flow.stages[5].status, Status::Pending);
    flow.stages[4].finish(Status::Completed, "Saved.");
    let review = flow.dispatch(&mut tx, &profile, None).await.unwrap();
    assert_eq!(review, [flow.stages[5].id]);
    assert_eq!(flow.stages[5].run_id, Some(run));
    flow.stages[5].finish(Status::Completed, "Reviewed.");
    flow.save(&mut tx, None).await.unwrap();

    // Revising finished work must not resubmit an earlier report.
    flow.reopen(&mut tx, &profile, Kind::Implement, "Update the writer.")
        .await
        .unwrap();
    flow.stages[4].finish(Status::Completed, "Saved.");
    let next = flow.dispatch(&mut tx, &profile, None).await.unwrap();
    assert!(next.is_empty());
    assert_eq!(flow.stages[5].run_id, None);
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn retrying_missing_tests_keeps_only_unfinished_reviews(db: PgPool) {
    let (_dir, state, router, project) = fixture(db).await;
    let path = format!("/api/projects/{project}/workflows");
    let created = ok(&router, "POST", &path, json!({})).await;
    let id = serde_json::from_value(created["id"].clone()).unwrap();
    let profile = state.profile().await.unwrap();
    let repo = state.project(project).await.unwrap().repo;
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, id)
        .await
        .unwrap();
    for stage in &mut flow.stages[..5] {
        stage.finish(Status::Completed, "Saved.");
        stage.revision = flow.head.clone();
    }
    flow.stages[4].gaps.push("Missing test.".into());
    flow.save(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();

    let first = Uuid::now_v7();
    let second = Uuid::now_v7();
    submit_report(&state, project, first).await;
    submit_report(&state, project, second).await;
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, id)
        .await
        .unwrap();
    assert_eq!(flow.stages[5].run_id, Some(first));
    assert_eq!(flow.stages[5].status, Status::Waiting);

    // Retry while each report awaits approval, then once more after both reviews.
    for expected in [Some(first), Some(second), None] {
        let prior = flow.stages[5].id;
        flow.reopen(&mut tx, &profile, Kind::Implement, "")
            .await
            .unwrap();
        assert_ne!(flow.stages[5].id, prior);
        assert_eq!(flow.stages[5].run_id, None);
        // The writer finishes with the same gap and no Git changes.
        flow.stages[4].revision = flow.head.clone();
        flow.stages[4].gaps.push("Missing test.".into());
        flow.stages[4].finish(Status::Completed, "No changes.");
        assert!(
            flow.dispatch(&mut tx, &profile, None)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(flow.stages[5].run_id, expected);
        if expected.is_some() {
            assert_eq!(flow.stages[5].status, Status::Waiting);
            flow.authorize(&mut tx, &repo, true).await.unwrap();
            flow.dispatch(&mut tx, &profile, Some(Kind::Maintain))
                .await
                .unwrap();
            flow.stages[5].finish(Status::Completed, "Reviewed.");
            flow.dispatch(&mut tx, &profile, None).await.unwrap();
        }
    }
    assert_eq!(flow.stages[5].status, Status::Pending);
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../db/migrations")]
#[ignore = "requires DATABASE_URL for disposable SQLx databases"]
async fn overlapping_reports_do_not_redirect_maintenance_approval(db: PgPool) {
    let (_dir, state, router, project) = fixture(db).await;
    let path = format!("/api/projects/{project}/workflows");
    let flow = ok(&router, "POST", &path, json!({})).await;
    let workflow: Uuid = serde_json::from_value(flow["id"].clone()).unwrap();
    let url = format!("{path}/{workflow}");
    let mut tx = store::lock(&state, project).await.unwrap();
    let mut ready = store::load(&mut tx, state.account_id, project, workflow)
        .await
        .unwrap();
    for row in &mut ready.stages[..4] {
        row.finish(Status::Completed, "Saved.");
        row.revision = ready.head.clone();
    }
    ready.stages[4].status = Status::Waiting;
    ready.save(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();

    let profile = state.profile().await.unwrap();
    let first = Uuid::now_v7();
    let second = Uuid::now_v7();
    submit_report(&state, project, first).await;
    // The draft ran before the writer was approved. Finishing implementation
    // must deliver its report without a new notification or a second run.
    let before = ok(&router, "GET", &url, Value::Null).await;
    assert_eq!(before["stages"][4]["status"], "waiting");
    assert_eq!(before["stages"][5]["status"], "pending");
    assert!(before["stages"][5]["run_id"].is_null());
    let mut tx = store::lock(&state, project).await.unwrap();
    ready.stages[4].finish(Status::Completed, "Saved.");
    ready.stages[4].revision = ready.head.clone();
    assert!(
        ready
            .dispatch(&mut tx, &profile, None)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
    assert_eq!(ready.stages[5].run_id, Some(first));
    assert_eq!(ready.stages[5].status, Status::Waiting);

    submit_report(&state, project, second).await;
    let waiting = ok(&router, "GET", &url, Value::Null).await;
    assert_eq!(waiting["stages"][5]["run_id"], first.to_string());
    assert_eq!(waiting["stages"][5]["status"], "waiting");

    let mut tx = store::lock(&state, project).await.unwrap();
    let mut flow = store::load(&mut tx, state.account_id, project, workflow)
        .await
        .unwrap();
    flow.stages[5].finish(Status::Completed, "Saved.");
    assert!(
        flow.dispatch(&mut tx, &profile, None)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
    let next = ok(&router, "GET", &url, Value::Null).await;
    assert_eq!(next["stages"][5]["run_id"], second.to_string());
    assert_eq!(next["stages"][5]["attempt"], 2);
    super::on_report(&state, project, second).await.unwrap();
    assert_eq!(ok(&router, "GET", &url, Value::Null).await, next);

    // A retry can save new evidence after approval and before the worker
    // submits its result. Check both sides of the report notification.
    let repo = state.project(project).await.unwrap().repo;
    let mut tx = store::lock(&state, project).await.unwrap();
    flow.authorize(&mut tx, &repo, true).await.unwrap();
    let [prior] = flow
        .dispatch(&mut tx, &profile, Some(Kind::Maintain))
        .await
        .unwrap()
        .try_into()
        .unwrap();
    tx.commit().await.unwrap();
    sqlx::query(
        "WITH changed AS (
            UPDATE execution.run SET generation=2 WHERE id=$1 RETURNING id
         ) INSERT INTO execution.report
            (run_id,generation,counts,result,summary_md,summary_html,report_md,report_html,parser_revision)
          SELECT id,2,'{}',$2,'','','','','test' FROM changed",
    ).bind(second).bind(json!({"results":[],"events":[]})).execute(&state.db).await.unwrap();
    let mut tx = store::lock(&state, project).await.unwrap();
    assert!(flow.authorize(&mut tx, &repo, true).await.is_err());
    tx.rollback().await.unwrap();
    super::on_report(&state, project, second).await.unwrap();
    let updated = ok(&router, "GET", &url, Value::Null).await;
    assert_eq!(updated["stages"][5]["run_id"], second.to_string());
    assert_eq!(updated["stages"][5]["status"], "waiting");
    assert_eq!(updated["stages"][5]["attempt"], 3);
    let status: String = sqlx::query_scalar("SELECT status FROM planning.stage WHERE id=$1")
        .bind(prior)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(status, "stopped");
    let stale = json!({"stage":"maintain","action":"approve","assignment_id":prior});
    assert_eq!(
        send(&router, "POST", &format!("{url}/control"), stale)
            .await
            .0,
        StatusCode::CONFLICT
    );
}
