use std::collections::BTreeSet;

use airstrike_cases::Case;
use airstrike_planner::Obligation;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The planner groups observations that can use the same steps. IDs, revisions
/// and the selected method come from that assignment, never from free text.
#[derive(Debug, Clone, Serialize)]
pub struct Assignment {
    pub id: String,
    pub suite_id: String,
    pub revision: u32,
    pub obligations: Vec<Obligation>,
}

/// Planned checks for one observation. A link does not count as run evidence.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub obligation_id: String,
    pub variant_ids: Vec<String>,
    pub check_ids: Vec<String>,
}

impl Assignment {
    /// Validate the actual review record, including all references and catalog
    /// rules. Completion here means ready for review, not accepted by a user.
    pub fn validate(&self, record: &str, links: &[Link]) -> Result<Case> {
        let case = Case::parse(record)?;
        // A generated draft cannot introduce references. A saved human case
        // can use pins that the asset service reads from the reviewed commit.
        ensure!(
            case.fixtures.is_empty() && case.rules.is_empty(),
            "State setup and comparisons directly. Do not invent fixture or rule versions."
        );
        self.validate_case(&case, links)?;
        Ok(case)
    }

    pub(crate) fn validate_case(&self, case: &Case, links: &[Link]) -> Result<()> {
        ensure!(
            case.id == self.id && case.suite_id == self.suite_id && case.revision == self.revision,
            "Keep the assigned case ID, suite ID and revision."
        );
        let assigned: BTreeSet<_> = self.obligations.iter().map(|o| &o.id).collect();
        ensure!(
            assigned == case.obligation_ids.iter().collect()
                && assigned == links.iter().map(|link| &link.obligation_id).collect()
                && assigned.len() == links.len(),
            "Each assigned obligation needs one case reference and one check link."
        );
        for item in &self.obligations {
            ensure!(
                item.selected
                    && item.method == case.method
                    && item.implementation == case.implementation,
                "Use the selected method and implementation for {}.",
                item.id
            );
        }
        // An open question still blocks release acceptance. Preserve it on
        // a usable draft when every required check has its own expectation.
        if let Some(issue) = case
            .diagnostics()
            .into_iter()
            .find(|d| d.path != "open_questions")
        {
            anyhow::bail!("{}: {}", issue.path, issue.message);
        }

        // A cleanup observation cannot establish the promised product effect.
        let checks: BTreeSet<_> = case
            .steps
            .iter()
            .filter(|s| !s.cleanup)
            .flat_map(|s| &s.checks)
            .filter(|c| c.required)
            .map(|c| &c.id)
            .collect();
        ensure!(
            checks.contains(&case.failure_check),
            "Set failure_check to a required behavior check ID."
        );
        let mut linked = BTreeSet::new();
        for link in links {
            ensure!(
                [&link.variant_ids, &link.check_ids].iter().all(|ids| ids
                    .iter()
                    .collect::<BTreeSet<_>>()
                    .len()
                    == ids.len()),
                "Do not repeat a check or variant ID within a link."
            );
            ensure!(
                !link.check_ids.is_empty() && link.check_ids.iter().all(|id| checks.contains(id)),
                "{} needs required behavior check IDs.",
                link.obligation_id
            );
            ensure!(
                !link.variant_ids.is_empty(),
                "{} needs variant IDs.",
                link.obligation_id
            );
            for id in &link.variant_ids {
                let mandatory = self
                    .obligations
                    .iter()
                    .any(|o| o.id == link.obligation_id && o.required);
                ensure!(
                    case.variants
                        .iter()
                        .any(|v| &v.id == id && (!mandatory || v.required)),
                    "Unknown or incorrectly optional variant {id}."
                );
                linked.insert(id);
            }
        }
        ensure!(
            case.variants.iter().all(|v| linked.contains(&v.id)),
            "Link every variant to a selected obligation."
        );
        if case.method == "property" {
            let expected = json!({
                "generator":case.parameters["generator"],
                "actual":case.parameters["trials"],
                "replay":case.parameters["replay"]
            });
            for resolved in case.resolve_all()? {
                ensure!(
                    resolved.steps.iter().flat_map(|s| &s.checks).any(|c| c.id
                        != case.failure_check
                        && c.comparison == "eq"
                        && checks.contains(&c.id)
                        && c.expected.as_ref() == Some(&expected)),
                    "Add a required generation check with expected {expected}, separate from failure_check."
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn fixture() -> (Assignment, serde_json::Value, Link) {
        let work = Assignment {
            id: "rename".into(),
            revision: 2,
            suite_id: "files".into(),
            obligations: vec![Obligation {
                id: "deny".into(),
                selected: true,
                method: "example".into(),
                implementation: "cli".into(),
                ..Default::default()
            }],
        };
        let case = json!({
            "schema_version":1,"id":"rename","revision":2,"title":"Reject rename","suite_id":"files",
            "obligation_ids":["deny"],"actor":"Viewer","operation":"rename",
            "boundary":"Real CLI","method":"example","implementation":"cli",
            "guarantee":"A viewer cannot rename files.","basis":"Commands table",
            "risk":"Refusal still changes a name.","failure_check":"saved",
            "setup":"Create a disposable file named Notes.",
            "variants":[{"id":"viewer","inputs":{"requested":"Ideas"}}],
            "steps":[
                {"id":"rename","action":"Request the new name.","inputs":["requested"],
                 "checks":[{"id":"status","observed":"Exit code","comparison":"eq","evidence":"Exit","expected":1}]},
                {"id":"read","action":"List files.",
                 "checks":[{"id":"saved","observed":"Filename","comparison":"eq","evidence":"List output","expected":"Notes"}]},
                {"id":"clean","action":"Remove file.","cleanup":true,
                 "checks":[{"id":"removed","observed":"File count","comparison":"eq","evidence":"List output","expected":0}]}
            ],
            "cleanup":"Delete the disposable file on every exit."
        });
        let link = Link {
            obligation_id: "deny".into(),
            variant_ids: vec!["viewer".into()],
            check_ids: vec!["status".into(), "saved".into()],
        };
        (work, case, link)
    }

    #[test]
    fn require_full_scope_and_unambiguous_observation_links() {
        let (work, case, link) = fixture();
        let check = |links: &[Link]| work.validate(&case.to_string(), links);
        assert!(check(std::slice::from_ref(&link)).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[link.clone(), link.clone()]).is_err());
        assert!(
            check(&[Link {
                check_ids: vec!["removed".into()],
                ..link.clone()
            }])
            .is_err()
        );
        assert!(
            check(&[Link {
                variant_ids: vec!["admin".into()],
                ..link
            }])
            .is_err()
        );
    }

    #[test]
    fn cannot_downgrade_a_required_observation_to_an_optional_variant() {
        let (mut work, mut case, link) = fixture();
        work.obligations[0].required = true;
        case["variants"][0]["required"] = json!(false);
        assert!(work.validate(&case.to_string(), &[link]).is_err());
    }

    #[test]
    fn require_a_property_observation_separate_from_generation_counts() {
        let (mut work, mut case, mut link) = fixture();
        work.obligations[0].method = "property".into();
        case["method"] = json!("property");
        case["parameters"] = json!({
            "domain":"Names of length 1..10","generator":"names","trials":10,
            "rule":"Renaming must not change the name","replay":"seed 1"
        });
        let counts = json!({"generator":"names","actual":10,"replay":"seed 1"});
        case["steps"][0]["checks"][0]["expected"] = counts;
        case["failure_check"] = json!("status");
        link.check_ids = vec!["status".into()];
        assert!(
            work.validate(&case.to_string(), std::slice::from_ref(&link))
                .is_err()
        );
        case["failure_check"] = json!("saved");
        link.check_ids.push("saved".into());
        assert!(work.validate(&case.to_string(), &[link]).is_ok());
    }

    #[test]
    fn reject_reassigned_revision_method_and_unbound_fixture() {
        let (work, case, link) = fixture();
        for (key, bad) in [
            ("revision", json!(3)),
            ("id", json!("different")),
            ("implementation", json!("service")),
            ("fixtures", json!({"data":"1"})),
            ("failure_check", json!("removed")),
            ("failure_check", json!("saved must equal the original name")),
        ] {
            let mut changed = case.clone();
            changed[key] = bad;
            assert!(
                work.validate(&changed.to_string(), std::slice::from_ref(&link))
                    .is_err(),
                "{key}"
            );
        }
    }
}
