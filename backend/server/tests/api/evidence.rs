use super::*;
use airstrike_model::{State, Verdict};

#[tokio::test]
async fn viewer_can_report_and_replay_a_failure_after_the_definition_changes() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Document integrity").await?;
        app.grant(&path, "viewer").await?;
        let mut broken = definitions::document_cases();
        broken["cases"][1]["steps"][1]["task"]["text"] = json!("document v2");
        app.save(&path, 1, broken).await?;
        let detail = app.launch(&path).await?;
        let done = app.wait_for(&detail, State::Finished).await?;
        assert_eq!(done.assessment.verdict, Verdict::Fail);
        assert_eq!(done.assessment.counts.pass, 1);
        assert_eq!(done.assessment.counts.fail, 1);

        app.save(&path, 2, definitions::document_cases()).await?;
        let report = app
            .get(
                &format!("{detail}/report?format=json"),
                &app.member,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(report["schema"], "airstrike.report.v1");
        assert_eq!(report["definition_revision"], 2);
        assert_eq!(report["run"]["id"], json!(done.id));
        assert_eq!(report["assessment"], json!(done.assessment));
        let replay = app
            .json(
                Request::post(format!("{detail}/replay"))
                    .header(header::AUTHORIZATION, &app.member),
                Value::Null,
                StatusCode::OK,
            )
            .await?;
        assert_eq!(replay, report["assessment"]);

        let history = app
            .get(&format!("{path}/runs"), &app.member, StatusCode::OK)
            .await?;
        assert_eq!(history.as_array().unwrap().len(), 1);
        let messages = app
            .get(&format!("{path}/messages"), &app.member, StatusCode::OK)
            .await?;
        assert_eq!(messages, json!([]));
        Ok(())
    })
    .await
}
