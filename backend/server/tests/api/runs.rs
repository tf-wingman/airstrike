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
async fn a_reviewed_slice_can_launch_and_replay_without_scheduling_adjacent_rows() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Large matrix").await?;
        let mut definition = definitions::document_cases();
        // This test exercises a generated Cartesian space, not a stored row list.
        definition.as_object_mut().unwrap().remove("matrices");
        let values = (0..1024).map(|n| n.to_string()).collect::<Vec<_>>();
        for key in ["source", "destination"] {
            definition["dimensions"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "key":key, "name":key, "values":values
                }));
        }
        app.save(&path, 1, definition).await?;
        let endpoint = format!("{path}/preview");
        let scope = json!({"campaign":"viewer","slice":{"number":1_048_576,"rows":1}});
        let plan = app.post(&endpoint, scope, StatusCode::OK).await?;
        assert_eq!(
            plan["configuration_range"],
            json!({
                "first":1_048_576,"last":1_048_576,"total":1_048_576,"slices":1_048_576
            })
        );
        assert_eq!(plan["assignments"].as_array().unwrap().len(), 1);
        assert_eq!(plan["assignments"][0]["config"]["source"], "1023");
        assert_eq!(plan["assignments"][0]["config"]["destination"], "1023");
        let runs = format!("{path}/runs");
        let mut alternate = plan["scope"].clone();
        alternate["slice"]["number"] = json!(1);
        app.post(
            &runs,
            json!({"scope":alternate,"digest":plan["digest"]}),
            StatusCode::CONFLICT,
        )
        .await?;
        let launched = app
            .post(
                &runs,
                json!({"scope":plan["scope"],"digest":plan["digest"]}),
                StatusCode::OK,
            )
            .await?;
        let detail = format!("{runs}/{}", launched["id"].as_str().unwrap());
        let done = app.wait_for(&detail, State::Finished).await?;
        assert_eq!(done.jobs.len(), 1);
        assert_eq!(done.assessment.counts.pass, 2);
        assert_eq!(json!(done.plan), plan);
        let summaries = app.get(&runs, &app.owner, StatusCode::OK).await?;
        assert_eq!(summaries.as_array().unwrap().len(), 1);
        assert_eq!(summaries[0]["scope"], plan["scope"]);
        let report = app
            .get(
                &format!("{detail}/report?format=json"),
                &app.owner,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(report["run"]["scope"], plan["scope"]);
        assert_eq!(report["configuration_range"], plan["configuration_range"]);
        assert_eq!(report["warnings"], plan["warnings"]);
        assert_eq!(
            app.json(
                Request::post(format!("{detail}/replay")).header(header::AUTHORIZATION, &app.owner),
                Value::Null,
                StatusCode::OK
            )
            .await?,
            json!(done.assessment)
        );
        Ok(())
    })
    .await
}

#[tokio::test]
async fn history_filters_and_single_summary_agree_with_target_history() -> Result<()> {
    with_app(async |app| {
        let path = app.target("History").await?;
        app.save(&path, 1, definitions::document_cases()).await?;
        let runs = format!("{path}/runs");
        let first = app.launch(&path).await?;
        app.wait_for(&first, State::Finished).await?;
        let last = app.launch(&path).await?;
        let cursor = app.wait_for(&last, State::Finished).await?.id;
        let all = app.get(&runs, &app.owner, StatusCode::OK).await?;
        let page = app
            .get(&format!("{runs}?limit=1"), &app.owner, StatusCode::OK)
            .await?;
        assert_eq!(page, json!([all[0]]));
        let older = app
            .get(
                &format!("{runs}?before={cursor}"),
                &app.owner,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(older, json!([all[1]]));
        let one = format!("{first}/summary");
        assert_eq!(app.get(&one, &app.owner, StatusCode::OK).await?, all[1]);
        let open = app
            .get(&format!("{runs}?open=true"), &app.owner, StatusCode::OK)
            .await?;
        assert_eq!(open, json!([]));
        for invalid in ["limit=0", "limit=201", "open=true&limit=1"] {
            app.get(
                &format!("{runs}?{invalid}"),
                &app.owner,
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await?;
        }
        let other = app.target("Unrelated").await?;
        for url in [
            format!("{other}/runs/{cursor}/summary"),
            format!("{other}/runs?before={cursor}"),
        ] {
            app.get(&url, &app.owner, StatusCode::NOT_FOUND).await?;
        }
        Ok(())
    })
    .await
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
