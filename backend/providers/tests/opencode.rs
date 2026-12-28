use airstrike_providers::{Connection, Error, Event, Turn};
use axum::{
    Json, Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Redirect, Response},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::{
    net::TcpListener,
    sync::mpsc,
    task::JoinHandle,
    time::{Duration, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Default)]
struct Service {
    calls: Vec<String>,
    session: Value,
    message: Value,
    denied: bool,
    lost_ack: bool,
    waiting_for_interrupt: bool,
    interrupted: bool,
    wrong_effort: bool,
    failed: bool,
    redirect: bool,
    starting: bool,
}

impl Service {
    fn respond(&mut self, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
        self.calls.push(format!("{method} {uri}"));
        assert_eq!(headers["authorization"], "Basic b3BlbmNvZGU6dGVzdA==");
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        let data = match (method, uri.path()) {
            (Method::GET, "/api/info") if self.redirect => {
                return Redirect::temporary("/api/redirected").into_response();
            }
            (Method::GET, "/api/info") => json!({"version":"2.6.7","hostname":"local","pid":123}),
            (Method::GET, "/api/model") if self.starting => {
                self.starting = false;
                json!({"location":{"directory":"/private"},"data":[
                    {"providerID":"opencode","id":"built-in","enabled":true,"variants":[],"name":"Local"}
                ]})
            }
            (Method::GET, "/api/model") => json!({
                "location":{"directory":"/private"},
                "data":[
                    {"providerID":"openai","id":"gpt-6.1-sol","name":"Sol","enabled":true,
                     "variants":[{"id":"high"},{"id":"medium"}],"experimental":{"defaultVariant":"medium"},
                     "settings":{"apiKey":"secret-key"},"headers":{"Authorization":"secret-header"}},
                    {"enabled":false,"id":"disabled"},
                    {"enabled":true,"type":"image","id":"different-modality"}
                ]
            }),
            (Method::POST, "/api/session") => {
                assert_eq!(
                    body["permissions"],
                    json!([{"action":"*","effect":"deny","resource":"*"}])
                );
                self.session = body;
                self.session["id"] = json!("ses_one");
                json!({"data":self.session})
            }
            (Method::GET, "/api/session/ses_one") => json!({"data":self.session}),
            (Method::GET, "/api/session/ses_one/inbox") => json!({"data":[]}),
            (Method::POST, "/api/session/ses_one/model") => {
                self.session["model"] = body["model"].clone();
                return StatusCode::NO_CONTENT.into_response();
            }
            (Method::POST, "/api/session/ses_one/prompt") => {
                assert!(body["text"].as_str().unwrap().contains("sample prompt"));
                assert!(body["id"].as_str().unwrap().starts_with("msg_"));
                self.message = body["id"].clone();
                if self.lost_ack {
                    return (StatusCode::BAD_GATEWAY, "provider details and secret-key")
                        .into_response();
                }
                json!({"data":{"id":self.message,"sessionID":"ses_one","type":"user"}})
            }
            (Method::GET, "/api/session/ses_one/message") => {
                let mut model = self.session["model"].clone();
                if self.wrong_effort {
                    model["variant"] = json!("low");
                }
                if self.interrupted {
                    json!({"data":[{"type":"idle","outcome":"interrupted"},{"type":"user","id":self.message}]})
                } else if !self.denied || self.waiting_for_interrupt {
                    // A queued prompt is still absent from message.list.
                    json!({"data":[{"type":"idle","outcome":"succeeded"},{"type":"user","id":"other"}]})
                } else if self.failed {
                    json!({"data":[{"type":"idle","outcome":"failed","error":{"message":"secret-key"}},
                                   {"type":"user","id":self.message}]})
                } else if uri.query().unwrap().contains("cursor=opaque%2Ftwo") {
                    json!({"data":[{"type":"user","id":self.message}]})
                } else {
                    json!({"data":[
                        {"type":"idle","outcome":"succeeded"},
                        {"type":"assistant","model":model,"finish":"stop","content":[
                            {"type":"reasoning","text":"private"},
                            {"type":"text","text":"done"},
                            {"type":"tool","text":"secret"}
                        ]}
                    ],"cursor":{"next":"opaque/two"}})
                }
            }
            (Method::GET, "/api/session/ses_one/permission") => {
                json!({"data":[{"id":"request_1","sessionID":"ses_one","action":"shell"}]})
            }
            (Method::POST, "/api/session/ses_one/permission/request_1/reply") => {
                assert_eq!(body, json!({"decision":"reject"}));
                self.denied = true;
                return StatusCode::NO_CONTENT.into_response();
            }
            (Method::DELETE, path) if path.starts_with("/api/session/ses_one/inbox/msg_") => {
                assert!(path.ends_with(self.message.as_str().unwrap()));
                return StatusCode::NO_CONTENT.into_response();
            }
            (Method::POST, "/api/session/ses_one/interrupt") => {
                self.interrupted = true;
                json!({"interrupted":true})
            }
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        Json(data).into_response()
    }
}

struct Fixture {
    state: Arc<Mutex<Service>>,
    client: Connection,
    server: JoinHandle<()>,
}

impl Fixture {
    async fn new(service: Service) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(service));
        let shared = state.clone();
        let router = Router::new().fallback(
            move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                let shared = shared.clone();
                async move { shared.lock().unwrap().respond(method, uri, headers, body) }
            },
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = Connection::OpenCode {
            endpoint,
            password: Some("test".to_owned()),
        };
        Self {
            state,
            client,
            server,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn turn() -> Turn {
    Turn {
        target_id: Uuid::new_v4(),
        thread: None,
        model: "openai/gpt-6.1-sol".into(),
        effort: Some("high".into()),
        instructions: "Answer in prose".into(),
        prompt: "sample prompt".into(),
    }
}

#[tokio::test]
async fn discovery_exposes_the_active_chat_catalog_without_vendor_settings() {
    let fixture = Fixture::new(Service::default()).await;
    let catalog = fixture.client.discover().await.unwrap();
    assert_eq!(catalog.version, "2.6.7");
    assert_eq!(catalog.models.len(), 1);
    let model = catalog.require("openai/gpt-6.1-sol", Some("high")).unwrap();
    assert_eq!(model.efforts, ["high", "medium"]);
    assert_eq!(model.default_effort.as_deref(), Some("medium"));
    assert!(!serde_json::to_string(&catalog).unwrap().contains("secret"));
}

#[tokio::test]
async fn waits_past_acceptance_denies_permissions_and_reconciles_the_matching_terminal_message() {
    let fixture = Fixture::new(Service {
        starting: true,
        ..Service::default()
    })
    .await;
    let mut request = turn();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let reply = timeout(
        Duration::from_secs(5),
        fixture
            .client
            .turn(request.clone(), CancellationToken::new(), Some(tx)),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(reply.text, "done");
    assert_eq!(reply.effort, request.effort);
    assert_eq!(reply.model, request.model);
    assert_eq!(rx.recv().await, Some(Event::Thread(reply.thread.clone())));
    assert_eq!(rx.recv().await, Some(Event::Started(reply.turn_id.clone())));
    assert_eq!(rx.recv().await, Some(Event::PermissionDenied));
    assert_eq!(rx.recv().await, Some(Event::Delta("done".to_owned())));
    assert_eq!(rx.recv().await, None);

    request.thread = Some(reply.thread.clone());
    request.effort = Some("medium".into());
    let resumed = fixture
        .client
        .turn(request.clone(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(resumed.thread, reply.thread);
    assert_ne!(resumed.turn_id, reply.turn_id);
    assert_eq!(resumed.effort, request.effort);
    let other = Fixture::new(Service::default()).await;
    assert_eq!(
        other
            .client
            .turn(request.clone(), CancellationToken::new(), None)
            .await,
        Err(Error::Binding)
    );
    assert_eq!(other.state.lock().unwrap().calls.len(), 2);
    request.target_id = Uuid::new_v4();
    assert_eq!(
        fixture
            .client
            .turn(request, CancellationToken::new(), None)
            .await,
        Err(Error::Binding)
    );
}

#[tokio::test]
async fn lost_acknowledgement_is_uncertain_and_never_resubmitted() {
    let fixture = Fixture::new(Service {
        lost_ack: true,
        ..Service::default()
    })
    .await;
    let error = fixture
        .client
        .turn(turn(), CancellationToken::new(), None)
        .await
        .unwrap_err();
    assert!(error.is_uncertain());
    assert!(!error.to_string().contains("secret"));
    assert_eq!(
        fixture
            .state
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.ends_with("/prompt"))
            .count(),
        1
    );
}

#[tokio::test]
async fn failed_and_downgraded_turns_are_not_success() {
    for (wrong_effort, expected) in [(true, Error::Mismatch), (false, Error::Failed)] {
        let fixture = Fixture::new(Service {
            wrong_effort,
            failed: !wrong_effort,
            denied: true,
            ..Service::default()
        })
        .await;
        assert_eq!(
            fixture
                .client
                .turn(turn(), CancellationToken::new(), None)
                .await,
            Err(expected)
        );
    }
}

#[tokio::test]
async fn cancellation_waits_for_the_matching_interrupted_idle_message() {
    let fixture = Fixture::new(Service {
        waiting_for_interrupt: true,
        ..Service::default()
    })
    .await;
    let cancel = CancellationToken::new();
    let interrupt = cancel.clone();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = fixture.client.clone();
    let task = tokio::spawn(async move { client.turn(turn(), cancel, Some(tx)).await });
    assert!(matches!(rx.recv().await, Some(Event::Thread(_))));
    assert!(matches!(rx.recv().await, Some(Event::Started(_))));
    interrupt.cancel();
    assert_eq!(
        timeout(Duration::from_secs(4), task)
            .await
            .unwrap()
            .unwrap(),
        Err(Error::Interrupted)
    );
    let state = fixture.state.lock().unwrap();
    assert!(state.interrupted);
    assert!(state.calls.last().unwrap().contains("/message"));
}

#[tokio::test]
async fn prohibits_remote_urls_injected_components_and_redirects() {
    for endpoint in [
        "http://example.invalid:1234",
        "http://0.0.0.0:1234",
        "http://127.0.0.1:1234/path",
        "http://user:secret@127.0.0.1:1234",
        "http://127.0.0.1:1234?next=remote",
    ] {
        let client = Connection::OpenCode {
            endpoint: endpoint.into(),
            password: None,
        };
        assert_eq!(client.discover().await, Err(Error::Configuration));
    }
    let fixture = Fixture::new(Service {
        redirect: true,
        ..Service::default()
    })
    .await;
    assert_eq!(fixture.client.discover().await, Err(Error::Unavailable));
    assert_eq!(fixture.state.lock().unwrap().calls.len(), 1);
}

#[tokio::test]
#[ignore = "requires an isolated OpenCode 2.6 server with the offline probe/test-model fixture"]
async fn installed_opencode_mock_creates_and_resumes() {
    let client = Connection::OpenCode {
        endpoint: std::env::var("AIRSTRIKE_TEST_OPENCODE_ENDPOINT").unwrap(),
        password: std::env::var("OPENCODE_SERVER_PASSWORD").ok(),
    };
    let mut request = turn();
    request.model = "probe/test-model".into();
    let reply = client
        .turn(request.clone(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(reply.text, "Offline test reply!");
    request.thread = Some(reply.thread.clone());
    let second = client
        .turn(request, CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(second.thread, reply.thread);
    assert_ne!(second.turn_id, reply.turn_id);
    assert_eq!(second.text, reply.text);
}
