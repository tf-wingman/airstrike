use super::Mode;
use airstrike_model::{AgentRole, Definition, Origin};

/// Derive the allowed operations from the server's authenticated request.
/// Never accept a role, endorsement or increase in authority from a reply.
pub(super) struct Scope {
    pub inventory: bool,
    pub matrix: bool,
    pub cases: bool,
    pub programs: bool,
    pub replace: bool,
    pub delete: bool,
    pub launch: bool,
}

impl Scope {
    pub fn for_request(role: AgentRole, mode: Mode) -> Option<Self> {
        use AgentRole::*;
        use Mode::*;
        match (role, mode) {
            (Coordinator, Run | Iterate | Discover | Edit)
            | (Discovery, Discover | Edit)
            | (Specification | CaseAuthor | ProgramAuthor, Edit) => {}
            _ => return None,
        }
        Some(Self {
            inventory: matches!(role, Coordinator | Discovery),
            matrix: matches!(role, Coordinator | Discovery | Specification),
            cases: matches!(role, Coordinator | CaseAuthor),
            programs: matches!(role, Coordinator | ProgramAuthor) && mode == Edit,
            replace: mode != Discover && role != Discovery,
            delete: mode == Edit && role != Discovery,
            launch: mode.launches(),
        })
    }

    pub fn editable(&self, origin: Origin) -> bool {
        self.replace && origin == Origin::Inferred
    }

    /// Only an explicit edit can replace or remove a draft. Older records
    /// without an origin have the same protection as manual entries.
    pub fn editable_draft(&self, origin: Option<Origin>) -> bool {
        self.delete && origin == Some(Origin::Inferred)
    }

    pub fn check(&self, changes: &Definition) -> Result<(), String> {
        let Definition {
            hosts,
            resources,
            dimensions,
            matrices,
            exclusions,
            actions,
            behaviors,
            cases,
            campaigns,
            agents,
            programs,
        } = changes;
        // An exclusion can suppress even a user-approved obligation.
        if !agents.is_empty() || !exclusions.is_empty() {
            return Err("Manage Agents and exclusions directly in the Target.".into());
        }
        if !self.inventory && (!hosts.is_empty() || !resources.is_empty())
            || !self.matrix
                && (!dimensions.is_empty()
                    || !matrices.is_empty()
                    || !actions.is_empty()
                    || !behaviors.is_empty())
            || !self.cases && (!cases.is_empty() || !campaigns.is_empty())
            || !self.programs && !programs.is_empty()
        {
            return Err("The proposed change exceeds this Agent's role or request.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentRole::*;
    use Mode::*;
    use airstrike_model::{Action, Agent, Exclusion, Host, Program, TestCase};

    #[test]
    fn only_the_coordinator_can_request_a_run() {
        for role in AgentRole::ALL {
            for mode in [Chat, Review, Discover, Edit, Run, Iterate] {
                let scope = Scope::for_request(*role, mode);
                assert_eq!(
                    scope.as_ref().is_some_and(|s| s.launch),
                    *role == Coordinator && matches!(mode, Run | Iterate)
                );
                if matches!(mode, Chat | Review) || *role == Analyst {
                    assert!(scope.is_none());
                }
            }
        }
    }

    #[test]
    fn one_out_of_scope_collection_invalidates_the_proposal() {
        let matrix = Scope::for_request(Specification, Edit).unwrap();
        let coordinator = Scope::for_request(Coordinator, Edit).unwrap();
        let mut changes = Definition::default();
        changes.actions.push(Action::default());
        assert!(matrix.check(&changes).is_ok());
        assert!(
            Scope::for_request(CaseAuthor, Edit)
                .unwrap()
                .check(&changes)
                .is_err()
        );
        changes.hosts.push(Host::default());
        assert!(matrix.check(&changes).is_err());
        assert!(
            Scope::for_request(Discovery, Discover)
                .unwrap()
                .check(&changes)
                .is_ok()
        );
        changes.cases.push(TestCase::default());
        assert!(
            Scope::for_request(Discovery, Discover)
                .unwrap()
                .check(&changes)
                .is_err()
        );
        changes.programs.push(Program::default());
        assert!(coordinator.check(&changes).is_ok());
        assert!(
            Scope::for_request(Coordinator, Run)
                .unwrap()
                .check(&changes)
                .is_err()
        );
        changes.agents.push(Agent::default());
        assert!(coordinator.check(&changes).is_err());
        changes.agents.clear();
        changes.exclusions.push(Exclusion::default());
        assert!(coordinator.check(&changes).is_err());
    }
}
