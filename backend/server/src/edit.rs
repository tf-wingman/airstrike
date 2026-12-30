//! Apply the same reference, authority and lineage checks to direct and
//! Agent-authored edits. Storage rechecks membership under the write lock.

use airstrike_core::{programs, validation};
use airstrike_model::{Access, Definition};
use airstrike_storage::{Error, Result};

pub fn validate_edit(access: Access, current: &Definition, next: &Definition) -> Result<()> {
    if access == Access::Viewer
        || (access != Access::Owner
            && (current.hosts != next.hosts || current.resources != next.resources))
    {
        return Err(Error::Forbidden);
    }
    // An omitted or empty matrix list restores implicit coverage across all
    // shared parameters. An older client could otherwise activate unticked work.
    if !current.matrices.is_empty()
        && next.matrices.is_empty()
        && next.cases.iter().any(|case| !case.disabled)
    {
        return Err(Error::Invalid(
            "Disable or remove all test cases when retiring the last Spec Matrix. Otherwise they could run across all shared parameters.".into(),
        ));
    }
    validation::validate(next).map_err(Error::Invalid)?;
    programs::validate_programs(next).map_err(Error::Invalid)?;
    programs::validate_lineage(current, next).map_err(Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Host, Program, SpecMatrix};

    fn legacy_documents() -> Definition {
        let mut def: Definition =
            serde_json::from_str(include_str!("../../../examples/document-checks.json")).unwrap();
        def.matrices.clear();
        def
    }

    #[test]
    fn an_import_omitting_the_last_matrix_cannot_activate_cases() {
        let imported = legacy_documents();
        let mut current = imported.clone();
        current.matrices.push(SpecMatrix {
            key: "editing".into(),
            ..Default::default()
        });
        assert!(validate_edit(Access::Owner, &imported, &current).is_ok());
        for access in [Access::Operator, Access::Owner] {
            assert!(matches!(
                validate_edit(access, &current, &imported),
                Err(Error::Invalid(message)) if message.contains("last Spec Matrix") && message.contains("shared parameters")
            ));
        }
        assert!(validate_edit(Access::Operator, &imported, &imported).is_ok());
    }

    #[test]
    fn retiring_a_matrix_can_leave_another_matrix_or_disable_all_cases() {
        let mut current = legacy_documents();
        for key in ["editing", "reading"] {
            current.matrices.push(SpecMatrix {
                key: key.into(),
                ..Default::default()
            });
        }
        let mut next = current.clone();
        next.matrices.pop();
        assert!(validate_edit(Access::Operator, &current, &next).is_ok());
        next.matrices.clear();
        next.cases[0].disabled = true;
        assert!(matches!(
            validate_edit(Access::Operator, &current, &next),
            Err(Error::Invalid(_))
        ));
        for case in &mut next.cases {
            case.disabled = true;
        }
        assert!(validate_edit(Access::Operator, &current, &next).is_ok());
        next.cases.clear();
        assert!(validate_edit(Access::Operator, &current, &next).is_ok());
    }

    #[test]
    fn only_owners_can_change_the_inventory() {
        let prior = Definition::default();
        let mut working = prior.clone();
        working.hosts.push(Host {
            key: "test".into(),
            name: "Test".into(),
            test: true,
            ..Default::default()
        });
        assert!(validate_edit(Access::Owner, &prior, &working).is_ok());
        assert!(matches!(
            validate_edit(Access::Operator, &prior, &working),
            Err(Error::Forbidden)
        ));
        assert!(validate_edit(Access::Operator, &working, &working).is_ok());
        assert!(matches!(
            validate_edit(Access::Viewer, &prior, &prior),
            Err(Error::Forbidden)
        ));
    }

    #[test]
    fn even_an_owner_cannot_override_a_default_program() {
        let mut working = Definition::default();
        working.programs.push(Program {
            key: "result_collector".into(),
            name: "Replaced".into(),
            ..Default::default()
        });
        assert!(matches!(
            validate_edit(Access::Owner, &Definition::default(), &working),
            Err(Error::Invalid(_))
        ));
    }
}
