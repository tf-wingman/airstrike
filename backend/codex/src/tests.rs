use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{DuplexStream, duplex};
use tokio_util::codec::{Framed, LinesCodec};

#[test]
fn checkpoint_requires_the_same_inputs_and_a_valid_structured_reply() {
    let build = || Request::new("designer", "item");
    let schema = json!({"type":"integer"});
    let request = build().schema(schema.clone());
    let key = request.checkpoint_key();
    assert_eq!(key, build().schema(schema.clone()).checkpoint_key());
    for other in [
        build(),
        build().schema(json!({"type":"string"})),
        build()
            .schema(schema.clone())
            .image("data:image/png;base64,YQ=="),
        Request::new("designer", "other").schema(schema.clone()),
        Request::new("writer", "item").schema(schema),
    ] {
        assert_ne!(key, other.checkpoint_key());
    }
    assert!(request.accepts_checkpoint(&json!(1)));
    assert!(!request.accepts_checkpoint(&json!("1")));
    assert!(!build().accepts_checkpoint(&json!(1)));
    assert!(
        !build()
            .schema(json!({"type":123}))
            .accepts_checkpoint(&json!(1))
    );
}

struct Mock(Framed<DuplexStream, LinesCodec>);

impl Mock {
    async fn read(&mut self, method: &str) -> Value {
        let line = self.0.next().await.unwrap().unwrap();
        let msg: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(msg["method"], method);
        msg
    }

    async fn write(&mut self, msg: Value) {
        self.0.send(msg.to_string()).await.unwrap();
    }

    async fn start(modify: impl FnMut(&mut Value)) -> (Result<Session>, Self) {
        Self::start_with_server(modify, "disabled").await
    }

    async fn start_with_server(
        mut modify: impl FnMut(&mut Value),
        status: &str,
    ) -> (Result<Session>, Self) {
        let (a, b) = duplex(64 * 1024);
        let mut server = Self(Framed::new(b, LinesCodec::new()));
        let client = Client::new("/neutral")
            .workspace("/checkout")
            .named("Example\n ·  Scope · scope-7")
            .timeout(Duration::from_secs(3));
        let mut thread = json!({
            "thread":{"id":"ours","ephemeral":false,"cwd":"/checkout","environments":[]},
            "instructionSources":["/codex/AGENTS.md"],
            "approvalPolicy":"never","sandbox":{"type":"readOnly","networkAccess":false},
            "model":MODEL,"reasoningEffort":EFFORT
        });
        modify(&mut thread);
        server
            .write(json!({"id":1,"result":{"codexHome":"/codex"}}))
            .await;
        server.write(json!({"id":2,"result":{"config":{"mcp_servers":{"external":{"command":"unused"}}}}})).await;
        server.write(json!({"id":3,"result":thread})).await;
        server
            .write(json!({"id":4,"result":{"data":[{"runtimeStatus":status}],"nextCursor":null}}))
            .await;
        server.write(json!({"id":5,"result":{}})).await;
        let session = Session::start(&client, Rpc::mock(a), "designer".into()).await;
        let init = server.read("initialize").await;
        assert_eq!(init["params"]["capabilities"]["experimentalApi"], true);
        server.read("initialized").await;
        assert_eq!(
            server.read("config/read").await["params"]["cwd"],
            "/checkout"
        );
        let request = server.read("thread/start").await;
        let p = &request["params"];
        assert_eq!(p["developerInstructions"], "designer");
        assert_eq!(p["cwd"], "/checkout");
        assert!(p.get("isolatedDynamicTools").is_none());
        assert!(p.get("dynamicTools").is_none());
        assert_eq!(
            p["config"]["mcp_servers"],
            json!({"external":{"enabled":false}})
        );
        assert_eq!(p["config"]["features"]["shell_tool"], false);
        assert_eq!(p["config"]["web_search"], "disabled");
        assert_eq!(p["config"]["project_doc_max_bytes"], 0);
        assert_eq!(p["environments"], json!([]));
        assert_eq!(p["allowProviderModelFallback"], false);
        assert_eq!(p["ephemeral"], false);
        assert_eq!(p["sandbox"], "read-only");
        if session.is_ok() {
            assert_eq!(
                server.read("mcpServerStatus/list").await["params"]["threadId"],
                "ours"
            );
            assert_eq!(
                server.read("thread/name/set").await["params"],
                json!({
                    "threadId":"ours", "name":"AirStrike · Example · Scope · scope-7"
                })
            );
        }
        (session, server)
    }

    async fn turn(&mut self) {
        self.write(json!({"id":6,"result":{"turn":{"id":"current","status":"inProgress"}}}))
            .await;
    }

    async fn event(&mut self, method: &str, fields: Value) {
        let mut params = json!({"threadId":"ours","turnId":"current"});
        params
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        self.write(json!({"method":method,"params":params})).await;
    }

    async fn answer(&mut self, text: &str) {
        self.event(
            "item/completed",
            json!({"item":{
                "type":"agentMessage","phase":"final_answer","text":text
            }}),
        )
        .await;
    }

    async fn done(&mut self, status: &str) {
        self.write(json!({"method":"turn/completed","params":{
            "threadId":"ours","turn":{"id":"current","status":status}
        }}))
        .await;
    }
}

fn schema() -> Value {
    json!({"type":"object","properties":{"ok":{"type":"boolean"}},
           "required":["ok"],"additionalProperties":false})
}

fn request() -> Request {
    Request::new("designer", "answer").schema(schema())
}

#[tokio::test]
async fn isolate_before_sending_evidence() {
    assert!(
        Mock::start_with_server(|_| {}, "connected")
            .await
            .0
            .is_err()
    );
    for (key, value) in [
        ("instructionSources", json!(["/checkout/AGENTS.md"])),
        ("model", json!("different")),
        ("reasoningEffort", json!("low")),
        ("sandbox", json!({"type":"dangerFullAccess"})),
    ] {
        assert!(
            Mock::start(|reply| reply[key] = value.clone())
                .await
                .0
                .is_err()
        );
    }
    for (key, value) in [
        ("ephemeral", json!(true)),
        ("cwd", json!("/other")),
        ("environments", json!([{"id":"local"}])),
    ] {
        assert!(
            Mock::start(|reply| reply["thread"][key] = value.clone())
                .await
                .0
                .is_err()
        );
    }
    let (session, _) = Mock::start(|_| {}).await;
    let mut session = session.unwrap();
    assert!(
        session
            .turn(Request::new("other", "prompt"), None, None)
            .await
            .is_err()
    );
    assert!(
        session
            .turn(request().image("file:///unavailable"), None, None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn require_correct_turn_and_schema_and_keep_progress_separate() {
    let (session, mut server) = Mock::start(|_| {}).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    // The daemon can deliver notifications before acknowledging turn/start.
    server
        .event("item/agentMessage/delta", json!({"delta":"stream"}))
        .await;
    server.turn().await;
    server
        .event(
            "turn/completed",
            json!({"turn":{"id":"stale","status":"failed"}}),
        )
        .await;
    server
        .event("model/rerouted", json!({"threadId":"other"}))
        .await;
    server.answer(r#"{"ok":true}"#).await;
    server
        .event(
            "item/completed",
            json!({"turnId":"stale","item":{"type":"agentMessage","text":"stale"}}),
        )
        .await;
    server
        .event(
            "item/completed",
            json!({"item":{"type":"agentMessage","phase":"commentary","text":"ignore"}}),
        )
        .await;
    server
        .event(
            "thread/tokenUsage/updated",
            json!({"tokenUsage":{"total":123}}),
        )
        .await;
    server.done("completed").await;
    let req = request().image("data:image/png;base64,YQ==");
    let reply = session.unwrap().turn(req, Some(tx), None).await.unwrap();
    let turn = server.read("turn/start").await;
    assert_eq!(turn["params"]["model"], MODEL);
    assert_eq!(turn["params"]["effort"], EFFORT);
    assert_eq!(turn["params"]["outputSchema"], schema());
    assert_eq!(turn["params"]["input"][1]["type"], "image");
    assert!(matches!(rx.recv().await, Some(Event::Started{turn_id, ..}) if turn_id=="current"));
    assert!(matches!(rx.recv().await, Some(Event::Delta{text}) if text=="stream"));
    assert_eq!(reply.json.unwrap(), json!({"ok":true}));
    assert_eq!(reply.usage.unwrap()["total"], 123);
}

#[tokio::test]
async fn fail_on_invalid_schema_result_or_failed_turn() {
    for (answer, status) in [
        ("not json", "completed"),
        (r#"{"ok":1}"#, "completed"),
        (r#"{"ok":true}"#, "failed"),
        (r#"{"ok":true}"#, "interrupted"),
    ] {
        let (session, mut server) = Mock::start(|_| {}).await;
        server.turn().await;
        server.answer(answer).await;
        server.done(status).await;
        let mut session = session.unwrap();
        assert!(session.turn(request(), None, None).await.is_err());
        assert!(!session.reusable);
    }
}

#[tokio::test]
async fn reject_unfinished_or_rerouted_output() {
    for disconnect in [true, false] {
        let (session, mut server) = Mock::start(|_| {}).await;
        server.turn().await;
        server.answer(r#"{"ok":true}"#).await;
        if !disconnect {
            server
                .event("model/rerouted", json!({"toModel":"other"}))
                .await;
        }
        if disconnect {
            tokio::io::AsyncWriteExt::shutdown(server.0.get_mut())
                .await
                .unwrap();
        }
        let error = session
            .unwrap()
            .turn(request(), None, None)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains(if disconnect {
            "disconnected"
        } else {
            "rerouted"
        }));
    }
}

#[tokio::test]
async fn steer_only_the_current_turn_and_interrupt() {
    let (session, mut server) = Mock::start(|_| {}).await;
    let (sender, controls) = mpsc::channel(3);
    let (events, mut logs) = mpsc::unbounded_channel();
    server.turn().await;
    let task = tokio::spawn(async move {
        session
            .unwrap()
            .turn(request(), Some(events), Some(controls))
            .await
    });
    server.read("turn/start").await;
    for id in ["stale", "current"] {
        sender
            .send(Control::Steer {
                expected_turn_id: id.into(),
                text: id.into(),
            })
            .await
            .unwrap();
    }
    let msg = server.read("turn/steer").await;
    let steer_id = &msg["id"];
    assert_eq!(msg["params"]["expectedTurnId"], "current");
    assert_eq!(msg["params"]["input"][0]["text"], "current");
    sender.send(Control::Interrupt).await.unwrap();
    let msg = server.read("turn/interrupt").await;
    assert_eq!(msg["params"]["turnId"], "current");
    server
        .write(json!({"id":steer_id,"error":{"message":"Too late to steer"}}))
        .await;
    server.write(json!({"id":msg["id"],"result":{}})).await;
    server.done("interrupted").await;
    assert!(
        task.await
            .unwrap()
            .err()
            .unwrap()
            .to_string()
            .contains("interrupted")
    );
    assert!(matches!(logs.recv().await, Some(Event::Started { .. })));
    assert!(matches!(
        logs.recv().await,
        Some(Event::SteerRejected { .. })
    ));
    assert!(matches!(
        logs.recv().await,
        Some(Event::SteerRejected { reason }) if reason == "Too late to steer"
    ));
}

#[tokio::test]
#[ignore = "sends a short synthetic assignment to each local Codex transport"]
async fn live_isolated_json_turn() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    for transport in [Transport::Proxy, Transport::Stdio] {
        let req =
            Request::new("Reply with a JSON object.", r#"Return {"ok":true}."#).schema(schema());
        let client = Client::new(scratch.path())
            .workspace(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .ancestors()
                    .nth(2)
                    .unwrap(),
            )
            .named("Synthetic connection test")
            .transport(transport)
            .timeout(Duration::from_secs(90));
        let reply = client.run(req).await?;
        assert_eq!(reply.model, MODEL);
        assert_eq!(reply.json, Some(json!({"ok":true})));
        let mut rpc = Rpc::connect(&client).await?;
        rpc.initialize().await?;
        let saved = rpc
            .call("thread/read", json!({"threadId":reply.thread_id}))
            .await?;
        assert_eq!(saved["thread"]["ephemeral"], false);
        assert_eq!(saved["thread"]["cwd"], json!(client.workspace));
        assert_eq!(
            saved["thread"]["name"],
            "AirStrike · Synthetic connection test"
        );
    }
    Ok(())
}

#[tokio::test]
async fn reject_tool_requests_and_stop_the_turn() {
    let (session, mut server) = Mock::start(|_| {}).await;
    server.turn().await;
    server
        .write(json!({
            "method":"item/tool/call","id":"server-call",
            "params":{"threadId":"ours","turnId":"current","tool":"example"}
        }))
        .await;
    let error = session
        .unwrap()
        .turn(request(), None, None)
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("Unexpected Codex request"));
    server.read("turn/start").await;
    let response: Value = serde_json::from_str(&server.0.next().await.unwrap().unwrap()).unwrap();
    assert_eq!(response["id"], "server-call");
    assert_eq!(response["error"]["code"], -32601);
    assert!(response.get("result").is_none());
    assert_eq!(
        server.read("turn/interrupt").await["params"]["turnId"],
        "current"
    );
}

#[tokio::test]
async fn reuse_a_conversation_without_reusing_an_earlier_answer() {
    let (session, mut server) = Mock::start(|_| {}).await;
    let mut session = session.unwrap();
    server.turn().await;
    server.answer(r#"{"ok":true}"#).await;
    server.done("completed").await;
    let first = session.turn(request(), None, None).await.unwrap();
    server.read("turn/start").await;
    server
        .write(json!({"id":7,"result":{"turn":{"id":"next"}}}))
        .await;
    server.answer(r#"{"ok":false}"#).await;
    server.done("completed").await;
    server
        .event(
            "item/agentMessage/delta",
            json!({"turnId":"next","delta":"partial"}),
        )
        .await;
    server
        .event(
            "item/completed",
            json!({"turnId":"next","item":{
                "type":"agentMessage","phase":"partial_answer","text":"partial"
            }}),
        )
        .await;
    server
        .write(json!({"method":"turn/completed","params":{
            "threadId":"ours","turn":{"id":"next","status":"completed"}
        }}))
        .await;
    let error = session.turn(request(), None, None).await.err().unwrap();
    assert!(error.to_string().contains("without a final answer"));
    assert_eq!(
        server.read("turn/start").await["params"]["threadId"],
        first.thread_id
    );
}
