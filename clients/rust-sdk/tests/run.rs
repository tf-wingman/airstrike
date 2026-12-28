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

#[tokio::test]
async fn event_cursor_requests_only_the_tail_and_never_skips_an_event_page() {
    let target = Uuid::new_v4();
    let (url, requests) = server([
        ok(r#"{"entries":[],"next":0,"more":false}"#),
        ok(r#"{"entries":[],"next":87000000000000001,"more":false}"#),
        ok(r#"{"entries":[{"sequence":3}],"next":3,"more":true}"#),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    assert_eq!(client.event_cursor(target).await.unwrap(), 0);
    assert_eq!(
        client.event_cursor(target).await.unwrap(),
        87000000000000001
    );
    assert_eq!(
        client.event_cursor(target).await.unwrap_err().code(),
        "protocol"
    );
    for request in requests.await.unwrap() {
        assert_eq!(
            request.line,
            format!("GET /api/v1/targets/{target}/events?tail=true HTTP/1.1")
        );
    }
}

#[tokio::test]
async fn inspection_preserves_event_and_log_cursors_and_report_format() {
    use airstrike_sdk::{EventQuery, LogQuery, ReportFormat};

    let (target, run, job, attempt) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (url, requests) = server([
        ok(r#"{"next":87000000000000001,"more":true}"#),
        ok("{}"),
        ok("{}"),
        ok("text"),
        ok("<p>html</p>"),
        ok("{}"),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    let page = client
        .logs(target, run, &LogQuery::default())
        .await
        .unwrap();
    assert!(page.more);
    let query = LogQuery {
        job_id: Some(job),
        attempt_id: Some(attempt),
        after: page.next,
        limit: 11,
    };
    client.logs(target, run, &query).await.unwrap();
    client
        .events(
            target,
            &EventQuery {
                after: 9,
                wait_ms: 2500,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for (format, expected) in [
        (ReportFormat::Text, "text"),
        (ReportFormat::Html, "<p>html</p>"),
        (ReportFormat::Json, "{}"),
    ] {
        assert_eq!(client.report(target, run, format).await.unwrap(), expected);
    }

    let requests = requests.await.unwrap();
    let base = format!("/api/v1/targets/{target}");
    for (i, path) in [
        format!("runs/{run}/logs?after=0&limit=100"),
        format!(
            "runs/{run}/logs?job_id={job}&attempt_id={attempt}&after=87000000000000001&limit=11"
        ),
        "events?after=9&limit=100&wait_ms=2500".into(),
        format!("runs/{run}/report?format=text"),
        format!("runs/{run}/report?format=html"),
        format!("runs/{run}/report?format=json"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(requests[i].line, format!("GET {base}/{path} HTTP/1.1"));
    }
}

#[tokio::test]
async fn artifact_download_preserves_binary_data() {
    let (target, run, artifact) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n\x89\x00\xff\n".to_vec();
    let (url, requests) = support::server_bytes([reply]).await;
    let client = Client::new(&url, "test").unwrap();
    let bytes = client.artifact(target, run, artifact).await.unwrap();
    assert_eq!(bytes, b"\x89\x00\xff\n");
    assert_eq!(
        requests.await.unwrap()[0].line,
        format!("GET /api/v1/targets/{target}/runs/{run}/artifacts/{artifact} HTTP/1.1")
    );
}

#[tokio::test]
async fn page_history_and_poll_one_run_within_its_target() {
    let (target, run) = (Uuid::new_v4(), Uuid::new_v4());
    let (url, requests) = server([
        ok(&format!(r#"[{{"id":"{run}"}}]"#)),
        ok("[]"),
        ok(&format!(
            r#"{{"id":"{run}","status":"running","finished_jobs":2}}"#
        )),
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    for limit in [0, 201] {
        let error = client.runs_page(target, limit, None).await.unwrap_err();
        assert_eq!(error.code(), "invalid_limit");
    }
    let first = client.runs_page(target, 1, None).await.unwrap();
    assert_eq!(first[0].id, run);
    let older = client
        .runs_page(target, 200, Some(first[0].id))
        .await
        .unwrap();
    assert!(older.is_empty());
    let summary = client.run_summary(target, run).await.unwrap();
    assert_eq!(summary.status, State::Running);
    assert_eq!(summary.finished_jobs, 2);
    let unknown = client
        .run_summary(target, Uuid::new_v4())
        .await
        .unwrap_err();
    assert_eq!(unknown.status(), Some(404));
    let requests = requests.await.unwrap();
    let base = format!("GET /api/v1/targets/{target}/runs");
    assert_eq!(requests[0].line, format!("{base}?limit=1 HTTP/1.1"));
    assert_eq!(
        requests[1].line,
        format!("{base}?limit=200&before={run} HTTP/1.1")
    );
    assert_eq!(requests[2].line, format!("{base}/{run}/summary HTTP/1.1"));
}
