use crate::validation::validate_parameters;
use anyhow::{Result, ensure};
use serde_json::{Value, json};

/// Measure one bound attempt. A native pass, the planned trial budget and
/// a fallback's fixed examples cannot supply a missing generated trial count.
/// Complete means the budget was exercised with replay data, regardless of verdict.
pub fn property_coverage(parameters: &Value, evidence: &Value) -> Result<Value> {
    validate_parameters("property", parameters)?;
    ensure!(evidence.is_object(), "expected a property evidence object");
    let budget = parameters["trials"].as_u64().unwrap();
    let matches = evidence["generator"] == parameters["generator"];
    let count = &evidence["actual"];
    ensure!(
        count.is_null() || count.is_u64(),
        "invalid generated trial count"
    );
    let actual = count.as_u64().filter(|_| matches);
    let replay = evidence["replay"]
        .as_str()
        .filter(|s| matches && !s.trim().is_empty());
    Ok(json!({
        "budget": budget,
        "actual": actual,
        "generated": actual.is_some_and(|n| n > 0),
        "replay": replay,
        "complete": actual == Some(budget) && replay.is_some()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::method;

    #[test]
    fn no_generation_credit_for_missing_counts_or_fixed_examples() {
        let params = &method("property").unwrap().example;
        for evidence in [
            json!({}),
            json!({"generator":"bounded_int","replay":"seed 10"}),
            json!({"generator":"fixed","actual":100,"replay":"fixture"}),
            json!({"actual":100}),
        ] {
            let coverage = property_coverage(params, &evidence).unwrap();
            assert!(coverage["actual"].is_null());
            assert_eq!(coverage["generated"], false);
            assert_eq!(coverage["complete"], false);
        }
    }

    #[test]
    fn trial_count_and_replay_are_separate_observations() {
        let params = &method("property").unwrap().example;
        let mut event = json!({"generator":"bounded_int","actual":100});
        let coverage = property_coverage(params, &event).unwrap();
        assert_eq!(coverage["generated"], true);
        assert_eq!(coverage["complete"], false);
        event["replay"] = json!("seed 10");
        for n in [0, 5, 100, 101] {
            event["actual"] = json!(n);
            let coverage = property_coverage(params, &event).unwrap();
            assert_eq!(coverage["actual"], n);
            assert_eq!(coverage["complete"], n == 100);
        }
        event["actual"] = json!(-1);
        assert!(property_coverage(params, &event).is_err());
        let mut invalid = params.clone();
        invalid["trials"] = json!(0);
        assert!(property_coverage(&invalid, &json!({})).is_err());
    }
}
