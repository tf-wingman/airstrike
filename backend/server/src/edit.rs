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
    validation::validate(next).map_err(Error::Invalid)?;
    programs::validate_programs(next).map_err(Error::Invalid)?;
    programs::validate_lineage(current, next).map_err(Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Host, Program};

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
