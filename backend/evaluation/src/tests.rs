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
fn identical_ids_can_disagree_on_the_required_effect() -> Result<()> {
    let row = candidate("rename");
    let mut other = row.clone();
    other.expected = "old name".into();
    other.boundary = "replica".into();
    other.method = "workflow".into();
    let a = plan(vec![row]);
    let b = plan(vec![other]);
    let report = compare(&[a.clone(), b, a])?;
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
fn no_selections_are_no_evidence() -> Result<()> {
    let empty = plan(vec![]);
    let report = compare(&[empty.clone(), empty.clone(), empty.clone()])?;
    assert!(report["lowest_selected_overlap"].is_null());
    assert!(report["pairs"]["AB"]["selected_overlap"].is_null());
    let report = compare(&[empty.clone(), empty, plan(vec![candidate("update")])])?;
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
    let report = compare(&[a, b, c])?;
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
