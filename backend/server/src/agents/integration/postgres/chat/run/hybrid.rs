//! A synthetic help assistant presents one protocol check and one judgment.

use super::*;
use airstrike_model::{AgentRole, Origin};
use serde_json::json;
use tokio::net::TcpListener;

const RUBRIC: &str = "Give the user one actionable next step for finding a saved document.";

async fn support_matrix(chat: &Chat) -> anyhow::Result<()> {
    let mut detail = chat.scope.detail().await?;
    detail.definition.actions = serde_json::from_value(json!([
        {"key":"respond","name":"Answer a support question"}
    ]))?;
    detail.definition.behaviors = serde_json::from_value(json!([
        {
            "key":"responded","action":"respond","name":"The assistant replies",
            "check":{"field":"http_status","comparison":"equals","value":"200"}
        },
        {
            "key":"helpful","action":"respond","name":"The advice is useful",
            "check":{"field":"grade","comparison":"equals","value":"pass",
                     "judge":"judge","rubric":RUBRIC}
        }
    ]))?;
    let edit = SaveDefinition {
        revision: detail.target.revision,
        definition: detail.definition,
        reason: "Describe the two outcomes of answering a question".into(),
    };
    chat.scope
        .save_definition(&Command::new("definition", Uuid::now_v7(), &edit)?, &edit)
        .await?;
    Ok(())
}

async fn author_case(chat: &Chat, origin: &str) -> anyhow::Result<()> {
    let proposal = json!({
        "answer":"Added the support response case.",
        "changes":{"cases":[{
            "key":"support","name":"Find a saved document","source":"User brief",
            "steps":[{
                "key":"ask","action":"respond","behaviors":["responded","helpful"],
                "task":{"kind":"http","url":format!("{origin}/help"),"method":"GET"}
            }]
        }]}
    });
    chat.simulator.answer(&proposal.to_string())?;
    let request = SendMessage {
        agent: AgentRole::CaseAuthor.to_string(),
        content: "/edit Check both outcomes for a GET request to the help endpoint".into(),
    };
    let command = Command::new("messages", Uuid::now_v7(), &request)?;
    let turn = chat
        .service
        .send(
            chat.scope.clone(),
            &command,
            request,
            chat.dispatcher.clone(),
        )
        .await?;
    let sent = chat.settled(turn.id).await?;
    assert_eq!(sent.status, MessageStatus::Completed, "{}", sent.error);
    let saved = chat.scope.detail().await?;
    assert_eq!(saved.target.revision, 4);
    assert_eq!(saved.definition.cases.len(), 1);
    assert_eq!(saved.definition.cases[0].origin, Origin::Inferred);
    assert_eq!(saved.definition.behaviors[1].origin, Origin::Manual);
    assert!(chat.scope.runs().await?.is_empty());
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0]["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains(origin)
    );
    Ok(())
}

#[tokio::test]
async fn case_author_sees_allowed_origin_and_preserves_human_checks() -> anyhow::Result<()> {
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    chat.enable_worker(vec![origin.clone()]).await?;
    support_matrix(&chat).await?;
    author_case(&chat, &origin).await?;
    Ok(())
}
