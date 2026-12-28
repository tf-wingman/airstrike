use airstrike_core::validation;
use airstrike_model::{Definition, Field, Task, Transport};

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
