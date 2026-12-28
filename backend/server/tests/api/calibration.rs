use super::*;
use airstrike_core::{execution, planner};
use airstrike_model::{Grade, Observation, Run, TargetDetail, Verdict};
use airstrike_storage::Command;

/// Feed a controlled Judge receipt through the real planner and evaluator.
/// No external provider or worker is needed to test the HTTP review lifecycle.
async fn graded(app: &App, path: &str) -> Result<Run> {
    let example = serde_json::from_str(include_str!("../../../../examples/refund-reply.json"))?;
    let detail: TargetDetail = serde_json::from_value(app.save(path, 1, example).await?)?;
    let plan = planner::compile(&detail, &Default::default()).map_err(anyhow::Error::msg)?;
    let mut run = execution::create(plan, "review fixture").map_err(anyhow::Error::msg)?;
    let work = execution::admit(&mut run, &[])
        .map_err(anyhow::Error::msg)?
        .unwrap();
    let observation = Observation {
        step: work.step.key.clone(),
        stdout: "Your refund will reach you on Friday.".into(),
        data: json!({"ticket":"R-214","status":"pending"}),
        grades: vec![Grade {
            behavior: "promise".into(),
            agent: "refund-review".into(),
            model: "gpt-6.1-sol".into(),
            effort: "high".into(),
            verdict: Verdict::Pass,
            provisional: true,
            reason: "No specific date found".into(),
            citations: vec!["/stdout".into()],
        }],
        ..Default::default()
    };
    execution::record(&mut run, &work, observation).map_err(anyhow::Error::msg)?;
    assert!(run.status.terminal());
    let cmd = Command::new("runs", Uuid::now_v7(), &run.plan.digest)?;
    Ok(app
        .store
        .scope(app.owner_id, run.target_id)
        .create_run(&cmd, run.plan.revision, &run)
        .await?)
}

#[tokio::test]
async fn human_judgments_are_scoped_correctable_and_independent_of_replay() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Support").await?;
        let other = app.target("Other").await?;
        let run = graded(app, &path).await?;
        let base = format!("{path}/runs/{}", run.id);
        let route = format!("{base}/calibration");
        let review = app.get(&route, &app.owner, StatusCode::OK).await?;
        assert_eq!(review["groups"][0]["eligible"], 1);
        assert_eq!(review["groups"][0]["reviewed"], 0);
        let selected = run
            .assessment
            .checks
            .iter()
            .find(|c| c.provisional)
            .unwrap();
        let request = json!({
            "assessment_digest":run.assessment.digest, "key":selected.key,
            "trial_id":selected.trial_id, "attempt_id":selected.attempt_id,
            "verdict":"fail", "reason":" Friday is a guarantee. "
        });
        let mut invalid = request.clone();
        invalid["attempt_id"] = json!(Uuid::now_v7());
        app.post(&route, invalid, StatusCode::UNPROCESSABLE_ENTITY)
            .await?;
        let mut stale = request.clone();
        stale["assessment_digest"] = json!("stale");
        app.post(&route, stale, StatusCode::CONFLICT).await?;
        app.grant(&path, "viewer").await?;
        app.json(
            write(Request::post(&route), &app.member, Uuid::now_v7()),
            request.clone(),
            StatusCode::FORBIDDEN,
        )
        .await?;
        let id = Uuid::now_v7();
        let vote = || write(Request::post(&route), &app.owner, id);
        let first = app.json(vote(), request.clone(), StatusCode::OK).await?;
        assert_eq!(first["reason"], "Friday is a guarantee.");
        assert_eq!(first["reviewer_id"], json!(app.owner_id));
        let report = app.get(&route, &app.member, StatusCode::OK).await?;
        assert_eq!(report["groups"][0]["false_accepts"], 1);
        app.get(&route, &app.outsider, StatusCode::NOT_FOUND)
            .await?;
        app.get(
            &format!("{other}/runs/{}/calibration", run.id),
            &app.owner,
            StatusCode::NOT_FOUND,
        )
        .await?;

        let mut correction = request.clone();
        correction["previous_id"] = first["id"].clone();
        correction["verdict"] = json!("inconclusive");
        correction["reason"] = json!("The policy excerpt is incomplete");
        let second = app.post(&route, correction.clone(), StatusCode::OK).await?;
        app.post(&route, correction, StatusCode::CONFLICT).await?;
        assert_eq!(app.json(vote(), request, StatusCode::OK).await?, first);
        let amended = app.get(&route, &app.member, StatusCode::OK).await?;
        assert_eq!(amended["groups"][0]["false_accepts"], 0);
        assert_eq!(amended["groups"][0]["reference_inconclusive"], 1);
        assert_eq!(amended["references"], json!([second]));
        let history = format!(
            "{route}/history?key={}&trial_id={}",
            selected.key, selected.trial_id
        );
        assert_eq!(
            app.get(&history, &app.member, StatusCode::OK).await?,
            json!([second, first])
        );
        let replay = app
            .json(
                Request::post(format!("{base}/replay")).header(header::AUTHORIZATION, &app.owner),
                Value::Null,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(replay, json!(run.assessment));
        assert_eq!(
            app.get(&format!("{path}/messages"), &app.owner, StatusCode::OK)
                .await?,
            json!([])
        );
        Ok(())
    })
    .await
}
