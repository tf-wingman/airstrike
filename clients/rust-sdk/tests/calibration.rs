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
