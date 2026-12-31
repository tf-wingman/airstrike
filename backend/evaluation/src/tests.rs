use super::*;

fn candidate(op: &str) -> Obligation {
    Obligation {
        operation_id: op.into(),
        actor: "editor".into(),
        initial_state: "draft".into(),
        variant: "valid".into(),
        event: "save".into(),
        observation: "next read".into(),
        expected: "new name".into(),
        prohibited: "deleted".into(),
        method: "example".into(),
        implementation: "service".into(),
        observations: vec!["saved".into()],
        estimate_secs: Some(2),
        decision: "include".into(),
        boundary: "real store".into(),
        ..Default::default()
    }
}

fn plan(items: Vec<Obligation>) -> Plan {
    select("s", "t", 5, 10, items, vec![])
}

#[test]
fn replay_keeps_the_deployment_identity() -> Result<()> {
    let mut a = plan(vec![candidate("rename")]);
    a.inputs_sha256 = Some("9".repeat(64));
    let report = compare(&[a.clone(), a.clone(), a], None)?;
    assert_eq!(report["plans"]["A"]["inputs_sha256"], "9".repeat(64));
    assert_eq!(report["plans"]["A"]["replay"]["matches_saved_plan"], true);
    assert_eq!(report["pairs"]["AB"]["same_inputs"], true);
    Ok(())
}

#[test]
fn compare_recorded_inputs_without_assuming_missing_hashes_match() -> Result<()> {
    let empty = plan(vec![]);
    let mut a = empty.clone();
    let mut b = empty.clone();
    a.inputs_sha256 = Some("1".repeat(64));
    b.inputs_sha256 = Some("2".repeat(64));
    let report = compare(&[a, b, empty], None)?;
    assert_eq!(report["pairs"]["AB"]["same_inputs"], false);
    assert_eq!(report["pairs"]["AC"].get("same_inputs"), Some(&Value::Null));
    Ok(())
}

#[test]
fn identical_ids_can_disagree_on_the_required_effect() -> Result<()> {
    let row = candidate("rename");
    let mut other = row.clone();
    other.expected = "old name".into();
    other.boundary = "replica".into();
    other.method = "workflow".into();
    let a = plan(vec![row]);
    let b = plan(vec![other]);
    let report = compare(&[a.clone(), b, a], None)?;
    let pair = &report["pairs"]["AB"];
    assert_eq!(report["lowest_selected_overlap"], 1.0);
    assert_eq!(
        pair["effect_changes"][0]["expected"],
        json!(["new name", "old name"])
    );
    assert_eq!(
        pair["method_changes"][0]["method"],
        json!(["example", "workflow"])
    );
    assert_eq!(
        pair["boundary_changes"][0]["boundary"],
        json!(["real store", "replica"])
    );
    Ok(())
}

#[test]
fn operation_agreement_cannot_substitute_for_exact_obligations() -> Result<()> {
    let a = plan(vec![candidate("rename")]);
    let mut changed = candidate("rename");
    changed.observation = "read again".into();
    let mut second = changed.clone();
    second.variant = "spaces".into();
    let mut omitted = changed.clone();
    omitted.variant = "later".into();
    omitted.method = "workflow".into();
    omitted.decision = "defer".into();
    let b = plan(vec![changed, second, omitted]);
    let c = plan(vec![candidate("rename"), candidate("update")]);
    let report = compare(&[a, b, c], None)?;
    assert_eq!(report["plans"]["B"]["selected_operations"], 1);
    let ab = &report["pairs"]["AB"];
    assert_eq!(ab["selected_overlap"], 0.0);
    assert_eq!(ab["selected_operation_overlap"], 1.0);
    assert_eq!(ab["operation_method_changes"], json!([]));
    assert_eq!(report["pairs"]["BC"]["selected_operation_overlap"], 0.5);
    assert_eq!(report["lowest_selected_overlap"], 0.0);
    Ok(())
}

#[test]
fn compare_method_and_implementation_pairs_across_different_obligations() -> Result<()> {
    let mut more = candidate("rename");
    more.variant = "second".into();
    more.method = "workflow".into();
    more.implementation = "cli".into();
    let a = plan(vec![candidate("rename"), more.clone()]);
    let mut other = candidate("rename");
    other.implementation = "cli".into();
    more.implementation = "service".into();
    more.observation = "after reload".into();
    let b = plan(vec![other, more]);
    let report = compare(&[a, b, plan(vec![])], None)?;
    let ab = &report["pairs"]["AB"];
    assert_eq!(ab["operation_common"], 1);
    assert_eq!(ab["operation_union"], 1);
    assert_eq!(
        ab["operation_method_changes"],
        json!([{
            "operation_id":"rename",
            "left":[["example","service"],["workflow","cli"]],
            "right":[["example","cli"],["workflow","service"]]
        }])
    );
    assert_eq!(report["pairs"]["AC"]["selected_operation_overlap"], 0.0);
    Ok(())
}

#[test]
fn no_selections_are_no_evidence() -> Result<()> {
    let empty = plan(vec![]);
    let report = compare(&[empty.clone(), empty.clone(), empty.clone()], None)?;
    assert!(report["lowest_selected_overlap"].is_null());
    assert!(report["pairs"]["AB"]["selected_overlap"].is_null());
    assert_eq!(
        report["pairs"]["AB"].get("selected_operation_overlap"),
        Some(&Value::Null)
    );
    let report = compare(
        &[empty.clone(), empty, plan(vec![candidate("update")])],
        None,
    )?;
    assert_eq!(report["lowest_selected_overlap"], 0.0);
    Ok(())
}

#[test]
fn retain_omissions_and_warn_on_different_limits_or_replay_drift() -> Result<()> {
    let mut required = candidate("update");
    required.required = true;
    let a = plan(vec![candidate("read"), required.clone()]);
    let mut b = plan(vec![required.clone()]);
    let c = select("s", "t", 5, 1, vec![required], vec![]);
    b.obligations[0].selection_reason = "changed".into();
    let report = compare(&[a, b, c], None)?;
    assert_eq!(report["pairs"]["AB"]["selected_overlap"], 0.5);
    assert_eq!(report["pairs"]["AC"]["same_limits"], false);
    assert_eq!(report["plans"]["B"]["replay"]["matches_saved_plan"], false);
    assert_eq!(report["plans"]["C"]["replay"]["matches_saved_plan"], true);
    assert_eq!(
        report["plans"]["C"]["missing_required"][0]["operation"],
        "update"
    );
    Ok(())
}

#[test]
fn inconsistent_indexes_cannot_inflate_overlap() {
    let mut a = plan(vec![candidate("read")]);
    a.selected.push("unknown".into());
    assert!(Index::new(&a).is_err());
    a.selected.pop();
    a.obligations[0].actor = "another person".into();
    assert!(Index::new(&a).is_err());
}

fn criterion(op: &str) -> Value {
    json!({"operation_id":op,"actor":"editor","variant":"valid","initial_state":"draft",
       "event":"save","observation":"next read","expected":"new name","prohibited":"deleted"})
}

#[test]
fn independent_criteria_expose_shared_blind_spots() -> Result<()> {
    let references: References = serde_json::from_value(json!({
        "critical":[criterion("read"),criterion("write")],
        "unassessable":{"undo":"No contract for a rollback."}
    }))?;
    let a = plan(vec![candidate("read")]);
    let mut different = candidate("read");
    different.prohibited = "overwritten".into();
    let b = plan(vec![different]);
    let c = select("s", "t", 1, 1, vec![candidate("read")], vec![]);
    let report = compare(&[a, b, c], Some(references))?;
    let by_reference = &report["references"];
    assert_eq!(by_reference["assessable"], 2);
    assert_eq!(
        by_reference["unassessable"]["undo"],
        "No contract for a rollback."
    );
    let plans = &by_reference["plans"];
    assert_eq!(plans["A"]["exact_matches"], 1);
    assert_eq!(plans["A"]["misses"][0]["operation"], "write");
    for (key, reason) in [("B", "different effect text"), ("C", "omitted")] {
        assert_eq!(plans[key]["exact_matches"], 0);
        let misses = plans[key]["misses"].as_array().unwrap();
        assert!(
            misses
                .iter()
                .any(|m| m["operation"] == "read" && m["reason"] == reason)
        );
    }
    Ok(())
}

#[test]
fn repeated_reference_cannot_raise_the_score() -> Result<()> {
    let references = serde_json::from_value(json!({"critical":[criterion("a"), criterion("a")]}))?;
    let p = plan(vec![candidate("a")]);
    assert!(compare(&[p.clone(), p.clone(), p], Some(references)).is_err());
    Ok(())
}
