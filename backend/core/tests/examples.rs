use airstrike_core::{evaluator, execution, planner, validation};
use airstrike_model::{
    Definition, Disposition, Field, LaunchScope, Target, TargetDetail, Task, Transport,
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
fn full_preview_keeps_the_missing_audit_check_separate() {
    let target = project();
    let plan = planner::compile(&target, &LaunchScope::default()).unwrap();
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
