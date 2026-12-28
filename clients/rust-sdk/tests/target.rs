mod support;

use airstrike_sdk::{Client, model::*};
use support::{ok, server};
use uuid::Uuid;

#[tokio::test]
async fn target_edits_probes_and_history_keep_their_scope_and_revision() {
    let (url, requests) = server([
        ok(r#"{"target":{"revision":4}}"#),
        ok("{}"),
        ok("{}"),
        ok("[]"),
        ok("{}"),
        ok(r#"[{"key":"linux"}]"#),
        ok(r#"{"available":true}"#),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    let id = Uuid::new_v4();
    let detail = client.target(id).await.unwrap();
    let metadata = UpdateTarget {
        revision: detail.target.revision,
        name: "demo".into(),
        ..Default::default()
    };
    client.update_target(id, &metadata).await.unwrap();
    let save = SaveDefinition {
        revision: 5,
        definition: detail.definition,
        reason: "add cases".into(),
    };
    client.save_definition(id, &save).await.unwrap();
    client.revisions(id).await.unwrap();
    client.revision(id, 4).await.unwrap();
    assert_eq!(client.bindings(id).await.unwrap()[0].key, "linux");
    let probe = ProbeRequest { host: "vm".into() };
    assert!(client.probe(id, &probe).await.unwrap().available);

    let requests = requests.await.unwrap();
    for (i, (method, suffix)) in [
        ("GET", ""),
        ("PATCH", ""),
        ("PUT", "/definition"),
        ("GET", "/revisions"),
        ("GET", "/revisions/4"),
        ("GET", "/bindings"),
        ("POST", "/probe"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            requests[i].line,
            format!("{method} /api/v1/targets/{id}{suffix} HTTP/1.1")
        );
        assert_eq!(
            requests[i].headers.contains_key("idempotency-key"),
            method != "GET"
        );
    }
    assert_eq!(requests[1].body, serde_json::to_string(&metadata).unwrap());
    assert_eq!(requests[2].body, serde_json::to_string(&save).unwrap());
    assert_eq!(requests[6].body, serde_json::to_string(&probe).unwrap());
}
