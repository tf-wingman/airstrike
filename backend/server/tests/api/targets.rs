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

impl App {
    pub(super) async fn target(&self, name: &str) -> Result<String> {
        let created = self
            .json(
                write(Request::post(TARGETS), &self.owner, Uuid::now_v7()),
                json!({"name":name}),
                StatusCode::OK,
            )
            .await?;
        Ok(format!("{TARGETS}/{}", created["id"].as_str().unwrap()))
    }

    pub(super) async fn grant(&self, target: &str, access: &str) -> Result<Value> {
        let path = format!("{target}/members/{}", self.member_id);
        self.json(
            write(Request::put(path), &self.owner, Uuid::now_v7()),
            json!({"access":access}),
            StatusCode::OK,
        )
        .await
    }
}

#[tokio::test]
async fn replaying_a_grant_does_not_reverse_a_revocation() -> Result<()> {
    with_app(async |app| {
        let first = app.target("First").await?;
        let second = app.target("Second").await?;
        let path = format!("{first}/members/{}", app.member_id);
        let key = Uuid::now_v7();
        let grant = || write(Request::put(&path), &app.owner, key);
        let access = json!({"access":"viewer"});
        let receipt = app.json(grant(), access.clone(), StatusCode::OK).await?;
        assert_eq!(receipt.as_array().unwrap().len(), 2);
        app.json(grant(), json!({"access":"owner"}), StatusCode::CONFLICT)
            .await?;
        let visible = app.get(&first, &app.member, StatusCode::OK).await?;
        assert_eq!(visible["target"]["access"], "viewer");
        app.get(&second, &app.member, StatusCode::NOT_FOUND).await?;
        app.get(
            &format!("{first}/members"),
            &app.member,
            StatusCode::FORBIDDEN,
        )
        .await?;
        app.json(
            write(Request::put(&path), &app.member, Uuid::now_v7()),
            json!({"access":"owner"}),
            StatusCode::FORBIDDEN,
        )
        .await?;

        app.grant(&first, "operator").await?;
        let label = app.get(&first, &app.member, StatusCode::OK).await?;
        assert_eq!(label["target"]["access"], "operator");
        app.json(
            write(Request::put(&path), &app.owner, Uuid::now_v7()),
            json!({"access":null}),
            StatusCode::OK,
        )
        .await?;
        assert_eq!(app.json(grant(), access, StatusCode::OK).await?, receipt);
        app.get(&first, &app.member, StatusCode::NOT_FOUND).await?;
        assert_eq!(
            app.get(TARGETS, &app.member, StatusCode::OK).await?,
            json!([])
        );
        Ok(())
    })
    .await
}
