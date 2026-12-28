use super::*;
use airstrike_model::{ConfigurationRange, ConfigurationSlice, Coverage, Dimension};

fn request(number: u32, rows: u32) -> LaunchScope {
    LaunchScope {
        slice: Some(ConfigurationSlice { number, rows }),
        ..Default::default()
    }
}

#[test]
fn numbered_slices_preserve_every_selected_check_and_prerequisite_once() {
    let mut detail = documents();
    let mut prerequisite = detail.definition.cases[0].clone();
    prerequisite.key = "prepare".into();
    detail.definition.cases[0].requires = vec![prerequisite.key.clone()];
    detail.definition.cases.push(prerequisite);
    let base = LaunchScope {
        cases: vec!["roundtrip".into()],
        ..Default::default()
    };
    let whole = compile(&detail, &base).unwrap();
    assert_eq!(whole.assignments.len(), 8);
    let mut assignments = vec![];
    let mut obligations = vec![];
    for number in 1..=2 {
        let mut selector = base.clone();
        selector.slice = request(number, 3).slice;
        let plan = compile(&detail, &selector).unwrap();
        assert!(!plan.truncated);
        assert_ne!(plan.digest, whole.digest);
        assert_eq!(
            plan.configuration_range,
            Some(ConfigurationRange {
                first: if number == 1 { 1 } else { 4 },
                last: if number == 1 { 3 } else { 4 },
                total: 4,
                slices: 2
            })
        );
        let job = plan
            .assignments
            .iter()
            .find(|a| a.case == "roundtrip")
            .unwrap();
        let rerun = subset(&plan, &job.key).unwrap();
        assert!(rerun.scope.slice.is_none() && rerun.configuration_range.is_none());
        assert_eq!(rerun.assignments.len(), 2);
        assignments.extend(plan.assignments);
        obligations.extend(plan.obligations);
    }
    assert_eq!(assignments, whole.assignments);
    assert_eq!(obligations, whole.obligations);
}

#[test]
fn jump_directly_to_the_last_filtered_row_of_a_million_configuration_grid() {
    let mut detail = documents();
    for name in ["source", "destination"] {
        detail.definition.dimensions.push(Dimension {
            key: name.into(),
            values: (0..1024).map(|i| i.to_string()).collect(),
            ..Default::default()
        });
    }
    let mut scope = request(1_048_576, 1);
    scope.host = "linux-a".into();
    scope.campaign = "viewer".into();
    let last = compile(&detail, &scope).unwrap();
    assert_eq!(
        last.configuration_range,
        Some(ConfigurationRange {
            first: 1_048_576,
            last: 1_048_576,
            total: 1_048_576,
            slices: 1_048_576
        })
    );
    assert_eq!(last.assignments.len(), 1);
    let job = &last.assignments[0];
    assert_eq!(job.hosts, ["linux-a"]);
    assert_eq!(job.config["role"], "viewer");
    assert_eq!(job.config["source"], "1023");
    assert_eq!(job.config["destination"], "1023");
    detail.definition.dimensions.reverse();
    assert_eq!(last.digest, compile(&detail, &scope).unwrap().digest);
    scope
        .when
        .insert("source".into(), vec!["8".into(), "2".into()]);
    scope.slice = request(2, 2).slice;
    let reduced = compile(&detail, &scope).unwrap();
    assert_eq!(reduced.configuration_range.unwrap().total, 2048);
    assert_eq!(reduced.assignments[0].config["source"], "2");
    assert_eq!(reduced.assignments[1].config["source"], "8");
}

#[test]
fn reject_invalid_windows_and_policies_that_need_a_global_sample() {
    let mut detail = documents();
    for scope in [
        request(0, 1),
        request(1, 0),
        request(5, 1),
        request(1, 16385),
    ] {
        assert!(compile(&detail, &scope).is_err());
    }
    let mut scope = request(1, 2);
    scope.campaign = "viewer".into();
    scope.when.insert("role".into(), vec!["editor".into()]);
    assert!(compile(&detail, &scope).is_err());
    scope.when.clear();
    detail.definition.campaigns[0].policy = Coverage::Pairwise;
    assert!(compile(&detail, &scope).unwrap_err().contains("Pairwise"));
    scope.policy = Some(Coverage::Exhaustive);
    assert_eq!(compile(&detail, &scope).unwrap().assignments.len(), 2);
}
