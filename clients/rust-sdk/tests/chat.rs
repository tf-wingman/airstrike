mod support;

use airstrike_sdk::{Client, model::*};
use support::{ok, server};
use uuid::Uuid;

#[tokio::test]
async fn model_discovery_and_chat_stay_in_the_selected_target() {
    let target = Uuid::new_v4();
    let (url, requests) = server([
        ok(r#"[{"provider":"codex","available":true}]"#),
        ok("[]"),
        ok("[]"),
        ok(r#"{"status":"queued"}"#),
        "HTTP/1.1 204 No Content\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    assert!(client.models(target).await.unwrap()[0].available);
    client.messages(target, None).await.unwrap();
    client.messages(target, Some("a&other=b")).await.unwrap();
    let body = SendMessage {
        agent: "agent-one.2".into(),
        content: "Inspect the definition".into(),
        ..Default::default()
    };
    assert!(
        client
            .send_message(target, &body)
            .await
            .unwrap()
            .status
            .active()
    );
    for key in ["", "..", "agent/../../runs", "agent?x", "%2e%2e", "a#frag"] {
        assert_eq!(
            client.interrupt(target, key).await.unwrap_err().code(),
            "agent"
        );
    }
    client.interrupt(target, &body.agent).await.unwrap();

    let requests = requests.await.unwrap();
    for (i, (method, path)) in [
        ("GET", "models"),
        ("GET", "messages"),
        ("GET", "messages?agent=a%26other%3Db"),
        ("POST", "messages"),
        ("POST", "agents/agent-one.2/interrupt"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            requests[i].line,
            format!("{method} /api/v1/targets/{target}/{path} HTTP/1.1")
        );
        assert_eq!(
            requests[i].headers.contains_key("idempotency-key"),
            method == "POST"
        );
    }
    assert_eq!(requests[3].body, serde_json::to_string(&body).unwrap());
}
