mod support;

use airstrike_sdk::{Client, model::*};
use support::{ok, server};
use uuid::Uuid;

#[tokio::test]
async fn reviewed_scope_and_digest_are_kept_and_control_can_return_a_successor() {
    let (target, run, job, successor) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (url, requests) = server([
        ok(r#"{"digest":"reviewed"}"#),
        ok(&format!(r#"{{"id":"{run}"}}"#)),
        ok("[]"),
        ok(r#"{"revision":8}"#),
        ok(&format!(r#"{{"id":"{successor}"}}"#)),
        ok(r#"{"verdict":"pass"}"#),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    let scope = LaunchScope {
        host: "linux".into(),
        campaign: "happy".into(),
        ..Default::default()
    };
    let plan = client.preview(target, &scope).await.unwrap();
    let start = StartRun {
        scope,
        digest: plan.digest,
    };
    let accepted = client.start_run(target, &start).await.unwrap();
    client.runs(target).await.unwrap();
    let frozen = client.run(target, accepted.id).await.unwrap();
    let retry = Control {
        revision: frozen.revision,
        job_id: Some(job),
        command: CommandKind::Retry,
    };
    assert_eq!(
        client.control(target, run, &retry).await.unwrap().id,
        successor
    );
    assert_eq!(
        client.replay(target, run).await.unwrap().verdict,
        Verdict::Pass
    );

    let requests = requests.await.unwrap();
    for (i, (method, path)) in [
        ("POST", "preview".into()),
        ("POST", "runs".into()),
        ("GET", "runs".into()),
        ("GET", format!("runs/{run}")),
        ("POST", format!("runs/{run}/control")),
        ("POST", format!("runs/{run}/replay")),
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
    assert_eq!(
        requests[0].body,
        serde_json::to_string(&start.scope).unwrap()
    );
    assert_eq!(requests[1].body, serde_json::to_string(&start).unwrap());
    assert_eq!(requests[4].body, serde_json::to_string(&retry).unwrap());
}
