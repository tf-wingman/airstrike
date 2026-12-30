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
        let tail = format!("{path}/events?tail=true");
        let end: EventPage =
            serde_json::from_value(app.get(&tail, &app.member, StatusCode::OK).await?)?;
        assert!(end.entries.is_empty() && !end.more);
        assert!(end.next >= events.next);
        // The dispatcher appends receipt logs after committing Finished.
        // If they land between reads, verify the cursor against this run's
        // actual events rather than assuming the two snapshots are identical.
        if end.next != events.next {
            let path = format!("{path}/events?after={}", events.next);
            let delta: EventPage =
                serde_json::from_value(app.get(&path, &app.member, StatusCode::OK).await?)?;
            assert!(delta.entries.iter().any(|entry| {
                entry.sequence == end.next
                    && entry.kind == "logs.appended"
                    && entry.run_id == Some(done.id)
            }));
        }
        app.get(&tail, &app.outsider, StatusCode::NOT_FOUND).await?;
        app.get(
            &format!("{tail}&after=1"),
            &app.member,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await?;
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

#[tokio::test]
async fn human_reports_are_rendered_with_the_requested_media_type_and_sandbox() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Reports").await?;
        app.save(&path, 1, definitions::document_cases()).await?;
        let detail = app.launch(&path).await?;
        let run = app.wait_for(&detail, State::Finished).await?;
        let report = format!("{detail}/report");
        for (suffix, mime) in [
            ("", "text/plain; charset=utf-8"),
            ("?format=html", "text/html; charset=utf-8"),
        ] {
            let request = Request::get(format!("{report}{suffix}"))
                .header(header::AUTHORIZATION, &app.owner)
                .body(Body::empty())?;
            let response = app.router.clone().oneshot(request).await?;
            assert_eq!(response.status(), StatusCode::OK);
            let headers = response.headers();
            assert_eq!(headers[header::CONTENT_TYPE], mime);
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            let policy = headers[header::CONTENT_SECURITY_POLICY].to_str()?;
            assert!(policy.split(';').any(|rule| rule.trim() == "sandbox"));
            let body = to_bytes(response.into_body(), 1024 * 1024).await?;
            assert!(std::str::from_utf8(&body)?.contains(&run.id.to_string()));
        }
        app.get(
            &format!("{report}?format=unsupported"),
            &app.owner,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await?;
        Ok(())
    })
    .await
}
