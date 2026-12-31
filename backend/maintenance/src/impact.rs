//! Translate changes into review tasks. A dependency edge can add work. Its
//! absence cannot prove that an unlisted operation is safe to omit.

use airstrike_cases::Case;
use airstrike_discovery::Inventory;
use airstrike_planner::Obligation;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The only payload for the versioned product repository. No run data,
/// model-authored prose, native diagnostics or observed values are fields here.
#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub schema_version: u32,
    pub source_revision: String,
    pub test_revision: String,
    pub proposals: BTreeSet<Proposal>,
    pub gaps: BTreeSet<String>,
}

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub case_id: String,
    pub revision: u32,
    pub variant_id: String,
    pub check_ids: BTreeSet<String>,
    pub suite_id: String,
    pub operation_ids: BTreeSet<String>,
    pub obligation_ids: Vec<String>,
    pub method: String,
    pub fixtures: Vec<String>,
    pub related_cases: BTreeSet<String>,
    pub action: String,
    pub scope: String,
    pub reason: String,
}

#[derive(Default)]
pub struct Design {
    pub inventory: Inventory,
    pub obligations: BTreeMap<String, Obligation>,
    pub cases: BTreeMap<String, Case>,
}

impl Design {
    /// Link every consumer of a named fixture. Different pinned versions can
    /// need separate changes, so do not assume that all consumers share a fix.
    pub fn propose(&self, case: &Case, action: &'static str, reason: &'static str) -> Proposal {
        let mut related_cases = BTreeSet::new();
        if !case.fixtures.is_empty() {
            for other in self.cases.values() {
                if other.id != case.id
                    && other
                        .fixtures
                        .keys()
                        .any(|id| case.fixtures.contains_key(id))
                {
                    related_cases.insert(other.id.clone());
                }
            }
        }
        let operation_ids = case
            .obligation_ids
            .iter()
            .filter_map(|id| self.obligations.get(id))
            .map(|item| item.operation_id.clone())
            .collect();
        Proposal {
            case_id: case.id.clone(),
            revision: case.revision,
            variant_id: String::new(),
            check_ids: BTreeSet::new(),
            suite_id: case.suite_id.clone(),
            operation_ids,
            obligation_ids: case.obligation_ids.clone(),
            method: case.method.clone(),
            fixtures: case.fixtures.keys().cloned().collect(),
            related_cases,
            action: action.into(),
            reason: reason.into(),
            scope: "Review this case and its fixture consumers. Check the owning suite for unindexed callers.".into(),
        }
    }

    /// Follow indexed callers transitively. Cycles stop at the first visited ID.
    pub fn changed(&self, paths: &[String], review: &mut Review) {
        if paths.is_empty() {
            return;
        }
        let changed: BTreeSet<_> = paths.iter().map(String::as_str).collect();
        let mut paths = changed.clone();
        let surfaces: BTreeMap<_, _> = self
            .inventory
            .surfaces
            .iter()
            .map(|s| (s.id.as_str(), s))
            .collect();
        let mut pending: Vec<_> = surfaces
            .values()
            .filter(|s| paths.contains(s.path.as_str()))
            .map(|s| s.id.as_str())
            .collect();
        let mut affected = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !affected.insert(id) {
                continue;
            }
            if let Some(surface) = surfaces.get(id) {
                paths.remove(surface.path.as_str());
                pending.extend(surface.callers.iter().map(String::as_str));
            } else {
                review.gaps.insert("A caller has no indexed operation. Trace its owning component before narrowing review.".into());
            }
        }
        if !paths.is_empty() {
            review.gaps.insert(format!(
                "{} changed source paths have no indexed operation. Refresh the product inventory.",
                paths.len()
            ));
        }
        let mut impacted = BTreeSet::new();
        let mut unplanned = affected.clone();
        for item in self.obligations.values() {
            let mut linked = item.evidence.iter().any(|basis| {
                basis
                    .rsplit_once(':')
                    .is_some_and(|(path, _)| changed.contains(path))
            });
            for id in item.surface_ids.iter().chain([&item.operation_id]) {
                linked |= affected.contains(id.as_str());
                unplanned.remove(id.as_str());
            }
            if linked {
                impacted.insert(item.id.as_str());
            }
        }
        let mut unlinked = impacted.clone();
        for case in self.cases.values() {
            if case
                .obligation_ids
                .iter()
                .any(|id| impacted.contains(id.as_str()))
            {
                for id in &case.obligation_ids {
                    unlinked.remove(id.as_str());
                }
                review.proposals.insert(self.propose(
                    case,
                    "Review the operation, the next reader and the test method against the new contract.",
                    "A changed file is linked to this case through an operation, caller or evidence.",
                ));
            }
        }
        for id in unlinked {
            review.gaps.insert(format!(
                "Obligation {id} needs a scope decision or a linked case for the changed operation."
            ));
        }
        for id in unplanned {
            if surfaces.contains_key(id) {
                review.gaps.insert(format!("Operation {id} changed or calls a changed operation. Review its component and scope."));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_discovery::Surface;
    use serde_json::json;

    fn design() -> Design {
        let mut design = Design::default();
        for (id, callers) in [
            ("save", vec!["task"]),
            ("task", vec!["save", "src/ui#action"]),
            ("independent", vec![]),
        ] {
            design.inventory.surfaces.push(Surface {
                id: id.into(),
                path: format!("{id}.rs"),
                callers: callers.into_iter().map(str::to_owned).collect(),
                ..Default::default()
            });
            design.obligations.insert(
                id.into(),
                Obligation {
                    id: id.into(),
                    operation_id: format!("op-{id}"),
                    surface_ids: vec![id.into()],
                    ..Default::default()
                },
            );
            let case = serde_json::from_value(json!({
                "schema_version":1,"revision":2,"id":id,"title":id,"suite_id":"storage","obligation_ids":[id],
                "method":"workflow","fixtures":{"storage":"v1"}
            })).unwrap();
            design.cases.insert(id.into(), case);
        }
        design
    }

    #[test]
    fn plan_can_read_edited_proposals_but_rejects_extra_result_fields() {
        let mut review = Review {
            schema_version: 1,
            ..Default::default()
        };
        design().changed(&["save.rs".into()], &mut review);
        let mut saved = serde_json::to_value(review).unwrap();
        saved["proposals"][0]["action"] = json!("Verify the updated contract.");
        let restored: Review = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), saved);
        saved["proposals"][0]["actual"] = json!("unapproved observation");
        assert!(serde_json::from_value::<Review>(saved).is_err());
    }

    #[test]
    fn changing_a_contract_also_reaches_cases_without_a_public_symbol() {
        let mut design = design();
        design.obligations.get_mut("save").unwrap().evidence = vec!["contract.md:24".into()];
        let mut review = Review::default();
        design.changed(&["contract.md".into()], &mut review);
        assert_eq!(review.proposals.len(), 1);
        assert_eq!(review.proposals.first().unwrap().case_id, "save");
    }

    #[test]
    fn follows_callers_terminates_cycles_and_names_fixture_consumers() {
        let mut review = Review::default();
        design().changed(&["save.rs".into()], &mut review);
        assert_eq!(review.proposals.len(), 2);
        assert!(review.proposals.iter().any(|p| p.case_id == "task"
            && p.related_cases.contains("independent")
            && p.operation_ids.contains("op-task")));
        assert!(review.gaps.iter().any(|g| g.contains("caller")));
    }

    #[test]
    fn unfamiliar_paths_and_omissions_widen_review_without_copying_paths() {
        let mut design = design();
        design.cases.remove("task");
        design.obligations.remove("save");
        let mut review = Review::default();
        design.changed(&["save.rs".into(), "private.rs".into()], &mut review);
        assert!(review.proposals.is_empty());
        assert!(review.gaps.iter().any(|g| g.contains("Operation save")));
        assert!(review.gaps.iter().any(|g| g.contains("Obligation task")));
        assert!(review.gaps.iter().any(|g| g.contains("source paths")));
        assert!(
            !serde_json::to_string(&review)
                .unwrap()
                .contains("private.rs")
        );
    }
}
