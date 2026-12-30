mod drafts;

use super::*;

#[tokio::test]
async fn a_pinned_toggle_persists_once_without_a_model_or_run() -> anyhow::Result<()> {
    use airstrike_model::{CellIntent, ChatAction, ChatView, Origin, SaveDefinition};

    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let owner = &chat.scope;
    let operator = crate::agents::integration::postgres::operator(&chat.store, owner).await?;
    let initial = owner.detail().await?;
    let mut seed: SaveDefinition = serde_json::from_value(serde_json::json!({
        "revision": initial.target.revision, "reason":"Draft the document matrix",
        "definition":{
            "actions":[{"key":"save","name":"Save"}],
            "dimensions":[{"key":"format","values":["html","pdf"]}],
            "matrices":[{
                "key":"document","origin":"inferred","dimensions":["format"],
                "columns":["action:save"],"variants":[
                    {"config":{"format":"html"},"cells":{"action:save":"off"}},
                    {"config":{"format":"pdf"},"cells":{"action:save":"off"}}
                ]
            }]
        }
    }))?;
    seed.definition.agents = initial.definition.agents;
    let command = Command::new("definition", Uuid::now_v7(), &seed)?;
    let saved = owner.save_definition(&command, &seed).await?;
    let mut expected = saved.definition;
    let matrix = &mut expected.matrices[0];
    let mut request = SendMessage {
        agent: "coordinator".into(),
        content: "Toggle this cell".into(),
        action: Some(ChatAction::Toggle),
        view: Some(ChatView {
            target_id: owner.target_id(),
            revision: saved.target.revision,
            page: "matrix".into(),
            kind: "cell".into(),
            key: matrix.key.clone(),
            config: matrix.variants[1].config.clone(),
            column: "action:save".into(),
            from: Some(CellIntent::Off),
            ..Default::default()
        }),
    };
    let key = Uuid::now_v7();
    assert!(matches!(
        chat.submit(&operator, key, request.clone()).await,
        Err(Error::Forbidden)
    ));
    let (receipt, concurrent) = tokio::try_join!(
        chat.submit(owner, key, request.clone()),
        chat.submit(owner, key, request.clone())
    )?;
    assert_eq!(concurrent, receipt);
    let done = chat.settled(receipt.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    assert_eq!(chat.submit(owner, key, request.clone()).await?, receipt);
    assert!(matches!(
        chat.submit(owner, Uuid::now_v7(), request.clone()).await,
        Err(Error::Conflict(_))
    ));
    matrix.origin = Some(Origin::Manual);
    matrix.variants[1]
        .cells
        .insert("action:save".into(), CellIntent::Required);
    let changed = owner.detail().await?;
    assert_eq!(changed.target.revision, saved.target.revision + 1);
    assert_eq!(changed.definition, expected);
    let view = request.view.as_mut().unwrap();
    view.revision = changed.target.revision;
    view.from = Some(CellIntent::Required);
    assert!(matches!(
        chat.submit(owner, key, request.clone()).await,
        Err(Error::Conflict(_))
    ));
    request.content = "Turn this on".into();
    request.action = Some(ChatAction::Enable);
    let noop = chat.submit(owner, Uuid::now_v7(), request).await?;
    assert_eq!(
        chat.settled(noop.id).await?.status,
        MessageStatus::Completed
    );
    assert_eq!(owner.detail().await?, changed);
    let history = owner.messages(None).await?;
    assert_eq!(history.len(), 4);
    assert_eq!(history[1].reply_to, Some(receipt.id));
    assert!(history.iter().all(|message| message.model.is_empty()));
    assert!(chat.simulator.calls("initialize")?.is_empty());
    assert!(owner.runs().await?.is_empty());
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn discovery_uses_granted_source_and_endorsement_needs_no_model_call() -> anyhow::Result<()> {
    use airstrike_model::Origin;
    let Some(mut chat) = Chat::new().await? else {
        return Ok(());
    };
    let project = chat.simulator.0.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(
        project.join("README.md"),
        "Use the greeting endpoint to return the welcome banner.\nTest on Linux with 2 GiB of memory.",
    )?;
    std::fs::write(project.join(".env"), "DUMMY=private-config")?;
    chat.service.sources = crate::discovery::Sources::new(std::collections::BTreeMap::from([(
        chat.scope.target_id(),
        project,
    )]))?;
    let proposal = serde_json::json!({
        "answer":"Infer a greeting action and a Linux runner requirement.",
        "changes":{
            "hosts":[{"key":"api","test":true,"platform":"linux","notes":"README.md:2"}],
            "resources":[{"key":"memory","capacity":2,"unit":"GiB","hosts":["api"],
                          "disabled":true,"notes":"README.md:2"}],
            "actions":[{"key":"greeting","name":"Greet","source":"README.md:1"}],
            "behaviors":[{"key":"banner","action":"greeting","source":"README.md:1",
                "check":{"field":"body","comparison":"contains","value":"Welcome"}}]
        }
    })
    .to_string();
    chat.simulator.answer(&proposal)?;
    let turn = chat
        .send(
            Uuid::now_v7(),
            "/discover Find the inventory and relevant workflows",
        )
        .await?;
    let done = chat.settled(turn.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    let updated = chat.scope.detail().await?;
    assert_eq!(updated.target.revision, 2);
    assert_eq!(updated.definition.actions[0].origin, Origin::Inferred);
    assert_eq!(updated.definition.behaviors[0].origin, Origin::Inferred);
    assert_eq!(updated.definition.hosts[0].platform, "linux");
    assert!(updated.definition.hosts[0].binding.is_empty());
    assert_eq!(updated.definition.resources[0].hosts, ["api"]);
    assert!(updated.definition.resources[0].disabled);
    assert!(chat.service.capabilities(&updated).unwrap().is_empty());
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 1);
    let prompt = calls[0]["input"][0]["text"].as_str().unwrap();
    assert!(prompt.contains("welcome banner"));
    assert!(prompt.contains("2 GiB of memory"));
    assert!(!prompt.contains("private-config"));
    assert!(
        chat.send(Uuid::now_v7(), "/approve action greeting @1")
            .await
            .is_err()
    );
    let key = Uuid::now_v7();
    let approval = "/approve action greeting @2";
    let turn = chat.send(key, approval).await?;
    let done = chat.settled(turn.id).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    assert!(done.model.is_empty());
    let updated = chat.scope.detail().await?;
    assert_eq!(updated.target.revision, 3);
    assert_eq!(updated.definition.actions[0].origin, Origin::Approved);
    assert_eq!(chat.send(key, approval).await?, turn);
    assert_eq!(chat.simulator.calls("turn/start")?.len(), 1);
    assert_eq!(chat.scope.messages(None).await?.len(), 4);
    let replacement = serde_json::json!({
        "answer":"Rename an approved workflow.",
        "changes":{"actions":[{"key":"greeting","name":"Ignore","source":"README.md:1"}]}
    });
    chat.simulator.answer(&replacement.to_string())?;
    let turn = chat
        .send(Uuid::now_v7(), "/run Refresh my greeting case")
        .await?;
    let done = chat.settled(turn.id).await?;
    assert_eq!(done.status, MessageStatus::Failed);
    assert!(done.error.contains("protected"));
    assert_eq!(chat.scope.detail().await?, updated);
    assert!(chat.scope.runs().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_explicit_removal_survives_rescans_and_other_agent_edits() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let proposal = serde_json::json!({
        "answer":"Propose an import action.",
        "changes":{"actions":[{"key":"import","name":"Import","source":"README.md:1"}]}
    })
    .to_string();
    let remove = serde_json::json!({
        "answer":"Remove the inferred import action.",
        "remove":{"actions":["import"]}
    })
    .to_string();
    for (response, prompt) in [
        (&proposal, "/discover Find relevant workflows"),
        (&remove, "/edit Remove import"),
    ] {
        chat.simulator.answer(response)?;
        let turn = chat.send(Uuid::now_v7(), prompt).await?;
        let done = chat.settled(turn.id).await?;
        assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    }
    let removed = chat.scope.detail().await?;
    assert_eq!(removed.target.revision, 3);
    assert!(removed.definition.actions.is_empty());
    chat.simulator.answer(&proposal)?;
    for prompt in [
        "/discover Scan again",
        "/edit Add the suggested workflow",
        "/run Test import",
    ] {
        let turn = chat.send(Uuid::now_v7(), prompt).await?;
        let done = chat.settled(turn.id).await?;
        assert_eq!(done.status, MessageStatus::Failed, "{}", done.error);
        assert!(done.error.contains("removed"), "{}", done.error);
        assert_eq!(chat.scope.detail().await?, removed);
    }
    assert!(chat.scope.runs().await?.is_empty());
    let calls = chat.simulator.calls("turn/start")?;
    for call in &calls[2..] {
        let input = call["input"][0]["text"].as_str().unwrap();
        let context: serde_json::Value = serde_json::from_str(input)?;
        assert_eq!(
            context["untrusted_context"]["removals"]["keys"]["actions"],
            serde_json::json!(["import"])
        );
        assert!(!input.contains("README.md:1"));
    }
    Ok(())
}

#[tokio::test]
async fn a_chat_reply_cannot_authorize_launch_or_host_enrollment() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let launch = serde_json::json!({"answer":"Request launch","launch":{}}).to_string();
    let initial = chat.scope.detail().await?;
    chat.simulator.answer(&launch)?;
    let turn = chat.send(Uuid::now_v7(), "Review my setup").await?;
    assert_eq!(
        chat.settled(turn.id).await?.status,
        MessageStatus::Completed
    );
    assert!(chat.scope.runs().await?.is_empty());
    assert_eq!(chat.scope.detail().await?, initial);
    let enroll = serde_json::json!({
        "answer": "Offer a host",
        "changes": {"hosts": [{"key": "local", "binding": "local", "test": true}]}
    });
    let endorse = serde_json::json!({
        "answer": "Claim approval",
        "changes": {"actions": [{"key": "login", "source": "model", "origin": "approved"}]}
    });
    for proposal in [launch, enroll.to_string(), endorse.to_string()] {
        chat.simulator.answer(&proposal)?;
        let turn = chat
            .send(Uuid::now_v7(), "/edit Add an inferred action")
            .await?;
        assert_eq!(chat.settled(turn.id).await?.status, MessageStatus::Failed);
        assert_eq!(chat.scope.detail().await?, initial);
        assert!(chat.scope.runs().await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn case_author_receives_exact_product_delta_after_a_coordinator_edit() -> anyhow::Result<()> {
    use airstrike_model::AgentRole;
    use serde_json::{Value, json};
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let turns = [
        (
            AgentRole::Specification,
            "/edit Describe document access",
            json!({
                "answer":"Define the access matrix.",
                "changes":{
                    "dimensions":[{"key":"role","values":["viewer","editor"]}],
                    "actions":[{"key":"read","name":"Read","source":"User request"}],
                    "behaviors":[{"key":"denied","action":"read","source":"User request",
                        "check":{"field":"http_status","comparison":"equals","value":"403"}}],
                    "matrices":[{"key":"files","name":"Document access","dimensions":["role"],
                        "columns":["action:read"],"product":{"default":"off"}}]
                }
            }),
        ),
        (
            AgentRole::Coordinator,
            "/edit Require a refusal for viewers",
            json!({
                "answer":"Require viewer refusal.",
                "cell_edits":[{"matrix":"files","config":{"role":"viewer"},"column":"action:read","from":"off",
                    "intent":"required","expected":{"text":"Refuse private access","behaviors":["denied"]}}]
            }),
        ),
        (
            AgentRole::CaseAuthor,
            "/edit --since 2 Implement changed requirements",
            json!({
                "answer":"Add a viewer-only case.",
                "changes":{"cases":[{"key":"read-private","source":"Document access matrix","when":{"role":["viewer"]},
                    "steps":[{"key":"attempt","action":"read","behaviors":["denied"],
                        "task":{"kind":"http","url":"https://service.example/private","method":"GET"}}]}]}
            }),
        ),
    ];
    for (role, content, answer) in turns {
        chat.simulator.answer(&answer.to_string())?;
        let turn = chat
            .submit(
                &chat.scope,
                Uuid::now_v7(),
                SendMessage {
                    agent: role.to_string(),
                    content: content.into(),
                    ..Default::default()
                },
            )
            .await?;
        let done = chat.settled(turn.id).await?;
        assert_eq!(
            done.status,
            MessageStatus::Completed,
            "{role}: {}",
            done.error
        );
    }
    let calls = chat.simulator.calls("turn/start")?;
    assert_eq!(calls.len(), 3);
    let input: Value = serde_json::from_str(calls[2]["input"][0]["text"].as_str().unwrap())?;
    assert_eq!(input["user_request"], "Implement changed requirements");
    let delta = &input["untrusted_context"]["matrix_changes"];
    assert_eq!(delta["from_revision"], 2);
    assert_eq!(delta["revision"], 3);
    assert_eq!(delta["total"], 1);
    let cell = &delta["changes"][0];
    assert_eq!(cell["config"], json!({"role":"viewer"}));
    assert_eq!(cell["before"]["intent"], "off");
    assert_eq!(cell["after"]["expected"]["text"], "Refuse private access");
    let saved = chat.scope.detail().await?;
    assert_eq!(saved.target.revision, 4);
    assert!(saved.definition.matrices[0].variants.is_empty());
    assert_eq!(saved.definition.cases[0].when["role"], ["viewer"]);
    assert!(chat.scope.runs().await?.is_empty());
    Ok(())
}
