use super::*;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn run(n: u128, status: State, revision: i32) -> RunSummary {
    RunSummary {
        id: id(n),
        target_id: id(5000),
        status,
        revision,
        ..Default::default()
    }
}

fn page(before: u128) -> Vec<RunSummary> {
    (1..before)
        .rev()
        .take(LIMIT as usize)
        .map(|n| run(n, State::Finished, 1))
        .collect()
}

#[test]
fn paging_a_long_history_preserves_open_linked_and_older_runs_across_refresh() {
    let target = id(5000);
    let mut history = History::default();
    let open = [run(247, State::Queued, 2), run(8, State::Stopped, 2)];
    let mut first = page(252);
    first[4].status = State::Queued;
    history.recent(target, first, open.to_vec());
    assert_eq!(history.rows.len(), PAGE + 1);
    assert_eq!(history.before, Some(id(202)));
    assert!(history.open(id(8)));
    assert!(history.open(id(247)));
    history.record(target, run(1, State::Finished, 7));
    history.older(target, id(202), page(202));
    assert_eq!(history.before, Some(id(152)));
    let mut refreshed = page(255);
    refreshed[7] = run(247, State::Finished, 3);
    history.recent(target, refreshed, vec![open[1].clone()]);
    assert_eq!(history.before, Some(id(152)));
    assert!(history.rows.iter().any(|r| r.id == id(163)));
    assert_eq!(history.rows[0].id, id(254));
    assert!(!history.open(id(247)));
    let mut requests = 0;
    while let Some(cursor) = history.before {
        requests += 1;
        history.older(target, cursor, page(cursor.as_u128()));
        assert!(requests <= 4);
    }
    assert_eq!(requests, 4);
    assert_eq!(history.rows.len(), 254);
    assert_eq!(history.rows.last().unwrap().revision, 7);
    assert!(history.rows.windows(2).all(|pair| pair[0].id > pair[1].id));
    assert!(history.open(id(8)));
    history.recent(target, page(255), vec![]);
    assert_eq!(history.before, None);
    assert_eq!(history.closing, [id(8)]);
    assert!(!history.open(id(8)));
    history.record(target, run(8, State::Finished, 3));
    assert!(history.closing.is_empty());
    assert!(history.rows.iter().all(|r| r.status.terminal()));
}

#[test]
fn a_burst_reopens_the_gap_and_ignores_a_superseded_cursor() {
    let target = id(5000);
    let mut history = History::default();
    history.recent(target, page(251), vec![]);
    history.older(target, id(201), page(201));
    history.recent(target, page(380), vec![]);
    assert_eq!(history.before, Some(id(330)));
    history.older(target, id(151), page(151));
    assert_eq!(history.before, Some(id(330)));
    assert!(history.rows.iter().any(|r| r.id == id(151)));
    while let Some(cursor) = history.before {
        history.older(target, cursor, page(cursor.as_u128()));
    }
    assert_eq!(history.rows.len(), 379);
    assert_eq!(history.rows.last().unwrap().id, id(1));
}

#[test]
fn a_full_last_page_and_cross_target_receipts_do_not_extend_history() {
    let target = id(5000);
    let mut history = History::default();
    history.recent(target, page(101), vec![]);
    assert_eq!(history.before, Some(id(51)));
    history.older(target, id(51), page(51));
    assert_eq!(history.before, None);
    assert_eq!(history.rows.len(), 100);
    history.record(
        target,
        RunSummary {
            id: id(800),
            target_id: id(999),
            ..Default::default()
        },
    );
    assert_eq!(history.rows.len(), 100);
    let mut selected = Run {
        id: id(101),
        target_id: target,
        revision: 4,
        ..Default::default()
    };
    history.record(target, RunSummary::from(&selected));
    assert!(!history.changed(&selected));
    history.record(target, run(101, State::Finished, 5));
    assert!(history.changed(&selected));
    selected.revision = 5;
    assert!(!history.changed(&selected));
}

#[tokio::test]
async fn a_snapshot_starts_at_the_event_tail_and_never_requests_all_runs_or_unchanged_evidence() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let client = Client::new(&url, "test-only-token").unwrap();
    let target = id(5000);
    let server = tokio::spawn(async move {
        let root = format!("/api/v1/targets/{target}");
        let mut requests = Vec::new();
        for turn in 0..9 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            while !data.ends_with(b"\r\n\r\n") {
                data.push(socket.read_u8().await.unwrap());
            }
            let request = std::str::from_utf8(&data)
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap();
            let route = request.strip_prefix(&root).unwrap();
            if turn == 0 {
                assert_eq!(route, "/events?tail=true");
            }
            requests.push(route.to_string());
            let body = if route.is_empty() {
                let mut detail = TargetDetail::default();
                detail.target.id = target;
                serde_json::to_vec(&detail).unwrap()
            } else if route == "/events?tail=true" {
                serde_json::to_vec(&EventPage {
                    next: 1_000_000,
                    ..Default::default()
                })
                .unwrap()
            } else if route == "/runs?open=true" {
                let open = if turn < 4 {
                    vec![run(8, State::Stopped, 2)]
                } else {
                    vec![]
                };
                serde_json::to_vec(&open).unwrap()
            } else if route == format!("/runs?limit={LIMIT}") {
                serde_json::to_vec(&page(252)).unwrap()
            } else if route == format!("/runs?limit={LIMIT}&before={}", id(202)) {
                serde_json::to_vec(&page(202)).unwrap()
            } else if route == format!("/runs/{}/summary", id(8)) {
                serde_json::to_vec(&run(8, State::Finished, 3)).unwrap()
            } else {
                panic!("Unexpected history request {route}")
            };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        }
        requests
    });

    async fn apply_reply(app: &mut Session, expected: Slot) {
        loop {
            if let Some(reply) = app.net.poll() {
                assert_eq!(reply.slot, expected);
                reply.result.unwrap()(app);
                return;
            }
            tokio::task::yield_now().await;
        }
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut app = Session::new(
            Network::new(&Context::default(), client.clone()),
            Theme::MaterialLight,
        );
        app.selected = Some(target);
        let first = snapshot(client.clone(), target, true).await.unwrap();
        assert_eq!(first.cursor, Some(1_000_000));
        app.work.history.recent(target, first.page, first.open);
        assert_eq!(app.work.history.open_count(), 1);
        app.older_runs();
        apply_reply(&mut app, Slot::OlderRuns).await;
        let second = snapshot(client, target, false).await.unwrap();
        assert_eq!(second.cursor, None);
        app.work.history.recent(target, second.page, second.open);
        assert_eq!(app.work.history.rows.len(), 101);
        let selected = Run {
            id: id(251),
            target_id: target,
            revision: 1,
            ..Default::default()
        };
        app.work.execution.selected = Some(selected.id);
        app.work.execution.run = Some(Arc::new(selected));
        app.refresh_completed(target);
        apply_reply(&mut app, Slot::ClosedRun).await;
        assert!(!app.net.busy(Slot::Run));
        assert!(app.work.history.rows.iter().all(|r| r.status.terminal()));
        let routes = server.await.unwrap();
        assert_eq!(
            routes.iter().filter(|r| *r == "/events?tail=true").count(),
            1
        );
        assert_eq!(routes.iter().filter(|r| r.contains("before=")).count(), 1);
    })
    .await
    .unwrap();
}
