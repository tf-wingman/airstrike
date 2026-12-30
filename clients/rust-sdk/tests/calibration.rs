mod support;

use airstrike_sdk::{Client, model::*};
use serde_json::json;
use support::{ok, server};
use uuid::Uuid;

#[tokio::test]
async fn read_frozen_comparisons_and_history_for_one_exact_check_and_trial() {
    let (target, run, trial_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let key = "step&trial_id=other #1";
    let latest = json!({"key":key,"trial_id":trial_id,"verdict":"fail"});
    let view = json!({
        "assessment_digest":"frozen",
        "groups":[{"behavior":"clear","reviewed":1,"false_accepts":1}],
        "references":[latest]
    });
    let history = json!([latest, {"verdict":"inconclusive"}]);
    let (url, requests) = server([ok(&view.to_string()), ok(&history.to_string())]).await;
    let client = Client::new(&url, "test").unwrap();
    let result = client.calibration(target, run).await.unwrap();
    assert_eq!(result.assessment_digest, "frozen");
    assert_eq!(result.groups[0].false_accepts, 1);
    let entries = client
        .calibration_history(target, run, key, trial_id)
        .await
        .unwrap();
    assert_eq!(entries[0], result.references[0]);
    assert_eq!(entries[1].verdict, Verdict::Inconclusive);
    let requests = requests.await.unwrap();
    let path = format!("GET /api/v1/targets/{target}/runs/{run}/calibration");
    assert_eq!(requests[0].line, format!("{path} HTTP/1.1"));
    assert_eq!(
        requests[1].line,
        format!("{path}/history?key=step%26trial_id%3Dother+%231&trial_id={trial_id} HTTP/1.1")
    );
    for request in requests {
        assert!(!request.headers.contains_key("idempotency-key"));
        assert!(request.body.is_empty());
    }
}

fn reference() -> ReferenceInput {
    ReferenceInput {
        assessment_digest: "frozen".into(),
        key: "answer".into(),
        trial_id: Uuid::new_v4(),
        attempt_id: Uuid::new_v4(),
        verdict: Verdict::Inconclusive,
        reason: "é".repeat(512),
        previous_id: None,
    }
}

#[tokio::test]
async fn append_pins_the_reviewed_input_and_leaves_conflicts_to_the_reviewer() {
    let (target, run, prior, key) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (url, requests) = server([
        ok(&json!({"id":prior}).to_string()),
        "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\n\r\n".into(),
    ])
    .await;
    let client = Client::new(&url, "test").unwrap();
    let first = reference();
    let saved = client.record_reference(target, run, &first).await.unwrap();
    assert_eq!(saved.id, prior);
    let correction = ReferenceInput {
        previous_id: Some(saved.id),
        verdict: Verdict::Fail,
        reason: "Required detail missing".into(),
        ..first.clone()
    };
    let error = client
        .with_key(key)
        .record_reference(target, run, &correction)
        .await
        .unwrap_err();
    assert!(error.is_conflict());
    assert!(!error.is_uncertain());
    let requests = requests.await.unwrap();
    assert_eq!(requests[1].headers["idempotency-key"], key.to_string());
    for (request, expected) in requests.iter().zip([first, correction]) {
        assert_eq!(
            request.line,
            format!("POST /api/v1/targets/{target}/runs/{run}/calibration HTTP/1.1")
        );
        assert_eq!(request.body, serde_json::to_string(&expected).unwrap());
        assert!(Uuid::parse_str(&request.headers["idempotency-key"]).is_ok());
    }
}

#[tokio::test]
async fn invalid_references_fail_locally_before_sending_a_write() {
    let (url, _) = server([]).await;
    let client = Client::new(&url, "test").unwrap();
    let invalid: [fn(&mut ReferenceInput); 9] = [
        |v| v.assessment_digest.clear(),
        |v| v.key.clear(),
        |v| v.trial_id = Uuid::nil(),
        |v| v.attempt_id = Uuid::nil(),
        |v| v.previous_id = Some(Uuid::nil()),
        |v| v.verdict = Verdict::Blocked,
        |v| v.reason = "  \n".into(),
        |v| v.reason = "NUL\0".into(),
        |v| v.reason.push('!'),
    ];
    for change in invalid {
        let mut input = reference();
        change(&mut input);
        let error = client
            .record_reference(Uuid::new_v4(), Uuid::new_v4(), &input)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "reference");
        assert!(error.request_key().is_none());
        if input.key.is_empty() {
            assert!(error.message().contains("assertion key"));
        }
    }
}
