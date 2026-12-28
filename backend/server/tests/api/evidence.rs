use super::*;
use airstrike_model::{EventPage, LogPage, State, Verdict};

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

#[tokio::test]
async fn paged_logs_and_evidence_stay_with_their_target() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Source").await?;
        let other = app.target("Independent").await?;
        app.grant(&path, "viewer").await?;
        app.save(&path, 1, definitions::document_cases()).await?;
        let detail = app.launch(&path).await?;
        let done = app.wait_for(&detail, State::Finished).await?;
        let job = &done.jobs[0];
        let attempt = job.trials[0].attempts[0].id;
        let log = format!("{detail}/logs?job_id={}&attempt_id={attempt}", job.id);
        let first: LogPage = serde_json::from_value(
            app.get(&format!("{log}&limit=1"), &app.member, StatusCode::OK)
                .await?,
        )?;
        assert!(first.more);
        assert_eq!(first.entries.len(), 1);
        assert_eq!(first.entries[0].sequence, first.next);
        let rest: LogPage = serde_json::from_value(
            app.get(
                &format!("{log}&after={}", first.next),
                &app.member,
                StatusCode::OK,
            )
            .await?,
        )?;
        assert!(rest.next > first.next);
        assert!(rest.entries.iter().all(|e| e.sequence > first.next));
        assert!(rest.entries.iter().any(|e| e.step_key == "reopen"));
        for entry in first.entries.iter().chain(&rest.entries) {
            assert_eq!(entry.run_id, done.id);
            assert_eq!(entry.job_id, Some(job.id));
            assert_eq!(entry.attempt_id, Some(attempt));
        }
        let events: EventPage = serde_json::from_value(
            app.get(&format!("{path}/events"), &app.member, StatusCode::OK)
                .await?,
        )?;
        assert!(events.entries.iter().any(|e| e.run_id == Some(done.id)));
        app.get(
            &format!("{path}/events"),
            &app.outsider,
            StatusCode::NOT_FOUND,
        )
        .await?;

        // A user with access to both Targets still cannot mix their IDs.
        let wrong = format!("{other}/runs/{}", done.id);
        for suffix in ["", "/logs", "/report?format=json"] {
            app.get(
                &format!("{wrong}{suffix}"),
                &app.owner,
                StatusCode::NOT_FOUND,
            )
            .await?;
            app.get(
                &format!("{detail}{suffix}"),
                &app.outsider,
                StatusCode::NOT_FOUND,
            )
            .await?;
        }
        app.post(
            &format!("{wrong}/replay"),
            Value::Null,
            StatusCode::NOT_FOUND,
        )
        .await?;
        Ok(())
    })
    .await
}
