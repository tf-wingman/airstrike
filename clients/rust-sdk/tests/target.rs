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

#[tokio::test]
async fn membership_and_incident_decisions_bind_to_the_right_principal_and_revision() {
    let (url, requests) = server([
        ok("[]"),
        ok("[]"),
        ok("[]"),
        ok(r#"[{"revision":8}]"#),
        ok("{}"),
    ])
    .await;
    let (target, principal, incident) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let client = Client::new(&url, "test").unwrap();
    client.members(target).await.unwrap();
    for access in [Some(Access::Viewer), None] {
        client
            .change_membership(target, principal, &ChangeMembership { access })
            .await
            .unwrap();
    }
    let revision = client.incidents(target).await.unwrap()[0].revision;
    let body = IncidentAction {
        revision,
        command: IncidentCommand::Deny,
        note: "Keep the current grant".into(),
    };
    client
        .incident_action(target, incident, &body)
        .await
        .unwrap();

    let requests = requests.await.unwrap();
    let base = format!("/api/v1/targets/{target}");
    assert_eq!(requests[0].line, format!("GET {base}/members HTTP/1.1"));
    assert_eq!(
        requests[1].line,
        format!("PUT {base}/members/{principal} HTTP/1.1")
    );
    assert_eq!(requests[1].body, r#"{"access":"viewer"}"#);
    assert_eq!(requests[2].body, r#"{"access":null}"#);
    assert_eq!(requests[3].line, format!("GET {base}/incidents HTTP/1.1"));
    assert_eq!(
        requests[4].line,
        format!("POST {base}/incidents/{incident} HTTP/1.1")
    );
    assert_eq!(requests[4].body, serde_json::to_string(&body).unwrap());
}
