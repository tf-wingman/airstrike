use super::*;

#[tokio::test]
async fn create_is_admin_only_and_replays_one_committed_target() -> Result<()> {
    with_app(async |app| {
        let input = json!({"name":"Example project"});
        let key = Uuid::now_v7();
        let create = || write(Request::post(TARGETS), &app.owner, key);
        let missing_key = Request::post(TARGETS).header(header::AUTHORIZATION, &app.owner);
        app.json(missing_key, input.clone(), StatusCode::BAD_REQUEST)
            .await?;
        app.json(
            write(Request::post(TARGETS), &app.member, key),
            input.clone(),
            StatusCode::FORBIDDEN,
        )
        .await?;
        app.json(
            create(),
            json!({"name":"Example project","access":"owner"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await?;

        let (first, second) = tokio::try_join!(
            app.json(create(), input.clone(), StatusCode::OK),
            app.json(create(), input, StatusCode::OK)
        )?;
        assert_eq!(first, second);
        assert_eq!(first["revision"], 1);
        assert_eq!(first["access"], "owner");
        app.json(create(), json!({"name":"Changed"}), StatusCode::CONFLICT)
            .await?;
        assert_eq!(
            app.get(TARGETS, &app.owner, StatusCode::OK).await?,
            json!([first])
        );

        // Administrative bootstrap privileges never imply Target membership.
        let path = format!("{TARGETS}/{}", first["id"].as_str().unwrap());
        assert_eq!(
            app.get(TARGETS, &app.outsider, StatusCode::OK).await?,
            json!([])
        );
        let unavailable = app.get(&path, &app.outsider, StatusCode::NOT_FOUND).await?;
        let absent = app
            .get(
                &format!("{TARGETS}/{}", Uuid::now_v7()),
                &app.outsider,
                StatusCode::NOT_FOUND,
            )
            .await?;
        assert_eq!(unavailable, absent);
        Ok(())
    })
    .await
}
