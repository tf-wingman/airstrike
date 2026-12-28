use super::*;
use airstrike_model::{Message, MessageRole, MessageStatus, Provider, ProviderCatalog};
use tokio::time::{Duration, sleep, timeout};

#[tokio::test]
async fn a_disconnected_provider_leaves_one_failed_user_turn_and_no_reply() -> Result<()> {
    with_app(async |app| {
        let path = app.target("Conversation").await?;
        app.grant(&path, "viewer").await?;
        let models = format!("{path}/models");
        app.get(&models, &app.outsider, StatusCode::NOT_FOUND)
            .await?;
        let catalogs: Vec<ProviderCatalog> =
            serde_json::from_value(app.get(&models, &app.member, StatusCode::OK).await?)?;
        assert_eq!(catalogs.len(), Provider::ALL.len());
        for catalog in catalogs {
            assert!(!catalog.available);
            assert!(catalog.models.is_empty());
            assert!(!catalog.message.is_empty());
        }

        let messages = format!("{path}/messages");
        let key = Uuid::now_v7();
        let send = || write(Request::post(&messages), &app.member, key);
        let input = json!({"agent":"coordinator","content":"Describe the available checks."});
        app.json(send(), input.clone(), StatusCode::FORBIDDEN)
            .await?;
        app.grant(&path, "operator").await?;
        let mut forged = input.clone();
        forged["role"] = json!("assistant");
        app.json(send(), forged, StatusCode::UNPROCESSABLE_ENTITY)
            .await?;

        let receipt = app.json(send(), input.clone(), StatusCode::OK).await?;
        assert_eq!(receipt["status"], "queued");
        assert_eq!(receipt["model"], "gpt-6.1-sol");
        assert_eq!(receipt["effort"], "high");
        assert_eq!(app.json(send(), input, StatusCode::OK).await?, receipt);
        let turn = timeout(Duration::from_secs(10), async {
            loop {
                let mut history: Vec<Message> =
                    serde_json::from_value(app.get(&messages, &app.member, StatusCode::OK).await?)?;
                assert_eq!(history.len(), 1);
                let message = history.remove(0);
                if !message.status.active() {
                    return Ok::<_, anyhow::Error>(message);
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await??;
        assert_eq!(json!(turn.id), receipt["id"]);
        assert_eq!(turn.actor, app.member_id);
        assert_eq!(turn.role, MessageRole::User);
        assert_eq!(turn.status, MessageStatus::Failed);
        assert!(!turn.error.is_empty());
        Ok(())
    })
    .await
}
