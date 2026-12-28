use super::*;
use airstrike_model::{Run, State, Verdict};
use tokio::time::{Duration, sleep, timeout};

impl App {
    pub(super) async fn wait_for(&self, path: &str, status: State) -> Result<Run> {
        timeout(Duration::from_secs(15), async {
            loop {
                let value = self.get(path, &self.owner, StatusCode::OK).await?;
                let run: Run = serde_json::from_value(value)?;
                if run.status == status {
                    return Ok(run);
                }
                ensure!(
                    !run.status.terminal(),
                    "Expected {status}, got {}",
                    run.status
                );
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await?
    }

    async fn request_plan(&self, path: &str) -> Result<Value> {
        let scope = json!({"campaign":"viewer","host":"local"});
        let plan = self
            .post(&format!("{path}/preview"), scope.clone(), StatusCode::OK)
            .await?;
        Ok(json!({"scope":scope,"digest":plan["digest"]}))
    }

    pub(super) async fn launch(&self, path: &str) -> Result<String> {
        let runs = format!("{path}/runs");
        let input = self.request_plan(path).await?;
        let run: Run = serde_json::from_value(self.post(&runs, input, StatusCode::OK).await?)?;
        Ok(format!("{runs}/{}", run.id))
    }
}

#[tokio::test]
async fn duplicate_launches_queue_one_scoped_run_and_preserve_its_receipt() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Document service").await?;
        app.save(&path, 1, definitions::document_cases()).await?;
        let runs = format!("{path}/runs");
        let request = app.request_plan(&path).await?;
        let key = Uuid::now_v7();
        let launch = || write(Request::post(&runs), &app.owner, key);
        let mut forged = request.clone();
        forged["plan"] = json!({"assignments":[]});
        app.json(launch(), forged, StatusCode::UNPROCESSABLE_ENTITY)
            .await?;
        let (first, second) = tokio::try_join!(
            app.json(launch(), request.clone(), StatusCode::OK),
            app.json(launch(), request.clone(), StatusCode::OK)
        )?;
        assert_eq!(first, second);
        let accepted: Run = serde_json::from_value(first.clone())?;
        assert_eq!(accepted.plan.assignments.len(), 1);
        assert_eq!(accepted.plan.assignments[0].case, "viewer-save");
        let detail = format!("{runs}/{}", accepted.id);
        let done = app.wait_for(&detail, State::Finished).await?;
        assert_eq!(done.plan, accepted.plan);
        assert_eq!(done.assessment.verdict, Verdict::Pass);
        assert_eq!(done.assessment.counts.pass, 2);
        assert_eq!(done.jobs.len(), 1);
        assert_eq!(done.jobs[0].host, "local");
        assert_eq!(done.jobs[0].trials[0].attempts.len(), 1);
        assert_eq!(done.jobs[0].trials[0].attempts[0].observations.len(), 2);

        let replay = app.json(launch(), request, StatusCode::OK).await?;
        assert_eq!(first, replay);
        let history = app.get(&runs, &app.owner, StatusCode::OK).await?;
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["id"], first["id"]);
        assert_eq!(history[0]["status"], "finished");
        assert_eq!(history[0]["cases"], json!(["viewer-save"]));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn an_operator_can_retry_one_job_once_without_rewriting_history() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Target with operators").await?;
        app.save(&path, 1, definitions::document_cases()).await?;
        app.grant(&path, "viewer").await?;
        let runs = format!("{path}/runs");
        app.json(
            write(Request::post(&runs), &app.member, Uuid::now_v7()),
            app.request_plan(&path).await?,
            StatusCode::FORBIDDEN,
        )
        .await?;
        let detail = app.launch(&path).await?;
        let done = app.wait_for(&detail, State::Finished).await?;
        let control = |id| write(Request::post(format!("{detail}/control")), &app.member, id);
        let retry = json!({"command":"retry","job_id":done.jobs[0].id,"revision":done.revision});
        let key = Uuid::now_v7();
        app.json(control(key), retry.clone(), StatusCode::FORBIDDEN)
            .await?;
        app.grant(&path, "operator").await?;
        let mut stale = retry.clone();
        stale["revision"] = json!(done.revision - 1);
        app.json(control(key), stale, StatusCode::CONFLICT).await?;

        let receipt = app
            .json(control(key), retry.clone(), StatusCode::OK)
            .await?;
        let queued: Run = serde_json::from_value(receipt.clone())?;
        assert_eq!(queued.parent_run_id, Some(done.id));
        assert_ne!(queued.id, done.id);
        assert_ne!(queued.jobs[0].id, done.jobs[0].id);
        let child = app
            .wait_for(&format!("{runs}/{}", queued.id), State::Finished)
            .await?;
        assert_eq!(child.assessment.verdict, Verdict::Pass);
        assert_eq!(
            app.get(&detail, &app.member, StatusCode::OK).await?,
            json!(done)
        );

        app.save(&path, 2, definitions::document_cases()).await?;
        assert_eq!(
            app.json(control(key), retry.clone(), StatusCode::OK)
                .await?,
            receipt
        );
        app.json(control(Uuid::now_v7()), retry.clone(), StatusCode::CONFLICT)
            .await?;
        app.grant(&path, "viewer").await?;
        app.json(control(key), retry, StatusCode::FORBIDDEN).await?;
        let history = app.get(&runs, &app.member, StatusCode::OK).await?;
        assert_eq!(history.as_array().unwrap().len(), 2);
        Ok(())
    })
    .await
}
