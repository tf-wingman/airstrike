use airstrike_core::{evaluator, execution, planner, validation};
use airstrike_model::{
    Definition, Disposition, Field, LaunchScope, Observation, Run, State, Target, TargetDetail,
    Task, Transport, Verdict,
};

fn document_checks() -> Definition {
    serde_json::from_str(include_str!("../../../examples/document-checks.json")).unwrap()
}

#[test]
fn the_tour_needs_only_the_default_echo_worker() {
    let definition = document_checks();
    validation::validate(&definition).unwrap();

    assert_eq!(definition.hosts.len(), 1);
    let host = &definition.hosts[0];
    assert_eq!(host.binding, "local");
    assert_eq!(host.transport, Transport::Local);
    assert!(host.test && !host.disabled);
    assert!(definition.agents.is_empty());
    assert!(definition.programs.is_empty());
    for case in &definition.cases {
        assert!(case.fixture.is_empty() && case.build.is_empty());
        for step in &case.steps {
            assert!(matches!(step.task, Task::Echo { .. }));
        }
    }
    for behavior in &definition.behaviors {
        assert_ne!(behavior.check.field, Field::Grade);
    }
}

fn project() -> TargetDetail {
    TargetDetail {
        target: Target {
            id: uuid::Uuid::now_v7(),
            revision: 1,
            ..Target::default()
        },
        definition: document_checks(),
    }
}

#[test]
fn product_example_links_checks_and_plans_exactly_the_six_ticked_cells() {
    let mut detail = project();
    detail.definition =
        serde_json::from_str(include_str!("../../../examples/product-matrix.json")).unwrap();
    let def = &detail.definition;
    validation::validate(def).unwrap();
    let matrix = &def.matrices[0];
    assert!(matrix.variants.is_empty());
    let totals = matrix.totals(def).unwrap();
    assert_eq!(
        (
            totals.rows,
            totals.required,
            totals.off,
            totals.not_applicable
        ),
        (4, 6, 5, 1)
    );
    let plan = planner::compile(&detail, &LaunchScope::default()).unwrap();
    assert_eq!(plan.obligations.len(), 6);
    assert_eq!(plan.assignments.len(), 6);
    let refusal = plan
        .obligations
        .iter()
        .find(|o| o.behavior == "refused")
        .unwrap();
    assert_eq!(refusal.config["format"], "text");
    assert_eq!(
        refusal.expected.as_deref(),
        Some("Refuse edits to a shared file")
    );
    let links = airstrike_model::ProductCaseQuery::default()
        .read(def)
        .unwrap()
        .links;
    let viewer = links.iter().find(|l| l.case == "view").unwrap();
    assert_eq!(viewer.config.as_ref(), Some(&refusal.config));
}

#[test]
fn full_preview_keeps_the_missing_audit_check_separate() {
    let target = project();
    let [matrix] = target.definition.matrices.as_slice() else {
        panic!("The document tour must open the Editing matrix");
    };
    assert_eq!(matrix.key, "editing");
    assert_eq!(matrix.variants.len(), 2);
    let plan = planner::compile(&target, &LaunchScope::default()).unwrap();
    assert_eq!(plan.obligations.len(), 5);
    assert_eq!(plan.assignments.len(), 2);
    let gap = plan
        .obligations
        .iter()
        .find(|obligation| obligation.disposition == Disposition::Missing)
        .unwrap();
    assert_eq!(gap.behavior, "attributed");
    assert_eq!(gap.config["role"], "editor");
    let queued = execution::create(plan, "tour").unwrap();
    let assessment = evaluator::assess(&queued);
    assert_eq!(assessment.coverage.applicable, 5);
    assert_eq!(assessment.coverage.selected, 4);
    assert_eq!(assessment.coverage.missing, 1);
    assert_eq!(assessment.coverage.evaluated, 0);
}

fn run_viewer(target: &TargetDetail) -> Run {
    let scope = LaunchScope {
        campaign: "viewer".to_owned(),
        host: "local".to_owned(),
        ..LaunchScope::default()
    };
    let plan = planner::compile(target, &scope).unwrap();
    assert_eq!(plan.assignments.len(), 1);
    assert_eq!(plan.assignments[0].case, "viewer-save");
    let mut run = execution::create(plan, "tour").unwrap();
    for key in ["save", "reopen"] {
        let work = execution::admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(work.host, "local");
        assert_eq!(work.step.key, key);
        let Task::Echo { text, .. } = &work.step.task else {
            panic!("Expected an echo fixture")
        };
        let observation = Observation {
            step: key.to_owned(),
            stdout: text.clone(),
            exit_code: Some(0),
            ..Observation::default()
        };
        execution::record(&mut run, &work, observation).unwrap();
    }
    assert_eq!(run.status, State::Finished);
    run
}

#[test]
fn a_refusal_alone_cannot_prove_the_document_is_unchanged() {
    let mut target = project();
    let first = run_viewer(&target);
    let original = evaluator::assess(&first);
    assert_eq!(first.assessment, original);
    assert_eq!(original.coverage.unselected, 3);
    assert_eq!(original.verdict, Verdict::Pass);
    assert_eq!(original.counts.pass, 2);

    target.target.revision += 1;
    let case = target
        .definition
        .cases
        .iter_mut()
        .find(|case| case.key == "viewer-save")
        .unwrap();
    let Task::Echo { text, .. } = &mut case.steps[1].task else {
        panic!("Expected an echo fixture")
    };
    *text = "document v2".to_owned();
    let second = run_viewer(&target);
    let broken = evaluator::assess(&second);
    assert_eq!(broken.verdict, Verdict::Fail);
    assert_eq!((broken.counts.pass, broken.counts.fail), (1, 1));
    let failed = broken
        .checks
        .iter()
        .find(|check| check.verdict == Verdict::Fail)
        .unwrap();
    assert_eq!(failed.behavior, "preserved");
    let saved = serde_json::to_vec(&first).unwrap();
    let restored = serde_json::from_slice(&saved).unwrap();
    assert_eq!(evaluator::replay(&restored).unwrap(), original);
}
