use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Suite};
use airstrike_planner::{Obligation, Plan};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Assignment, Link};

pub const DESIGN_PATH: &str = "inventories/design.json";

/// The index records the last machine-written version, not review status.
/// Never overwrite a case the reviewer has changed since then.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub schema_version: u32,
    pub source_revision: String,
    families: BTreeMap<String, Family>,
    #[serde(default)]
    pub(crate) procedures: BTreeMap<String, String>,
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Family {
    revision: u32,
    case_digest: String,
    input_digest: String,
    links: Vec<Link>,
}

pub(crate) fn digest(record: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(record)?)))
}

fn inputs(obligations: &[Obligation]) -> Result<String> {
    // Agent cost estimates and bookkeeping changes do not alter a design.
    digest(
        &obligations
            .iter()
            .map(|o| {
                (
                    &o.id,
                    &o.method,
                    &o.implementation,
                    &o.boundary,
                    &o.expected,
                    &o.prohibited,
                    &o.evidence,
                    &o.observations,
                    o.required,
                )
            })
            .collect::<Vec<_>>(),
    )
}

fn task_id(task: &str, suites: &BTreeMap<String, Suite>) -> Result<String> {
    if let Some(suite) = suites.values().find(|s| s.title == task) {
        return Ok(suite.id.clone());
    }
    let slug = task
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let prefix = if slug.is_empty() {
        "task"
    } else {
        &slug[..slug.len().min(64)]
    };
    Ok(format!("{prefix}-{}", &digest(&task)?[..8]))
}

impl Assignment {
    pub(crate) fn gap(&self, reason: &str) -> String {
        let ids = self
            .obligations
            .iter()
            .map(|o| o.id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!("{} ({ids}). {reason}", self.id)
    }
}

impl Design {
    pub fn new(source_revision: String) -> Self {
        Self {
            schema_version: 1,
            source_revision,
            families: BTreeMap::new(),
            procedures: BTreeMap::new(),
            gaps: vec![],
        }
    }

    /// Keep the planner's selection order. One assignment covers each group
    /// that shared a setup cost in the scope decision.
    pub fn pending(
        &mut self,
        plan: &Plan,
        cases: &BTreeMap<String, Case>,
        suites: &BTreeMap<String, Suite>,
        revise: bool,
    ) -> Result<Vec<Assignment>> {
        ensure!(
            self.schema_version == 1 && plan.schema_version == 1,
            "Unsupported plan or design version."
        );
        let selected: BTreeMap<_, _> = plan
            .obligations
            .iter()
            .filter(|o| o.selected)
            .map(|o| (&o.id, o))
            .collect();
        ensure!(
            selected.len() == plan.selected.len(),
            "Scope selections differ from the marked obligations."
        );
        let mut groups: BTreeMap<String, Vec<Obligation>> = BTreeMap::new();
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        for id in &plan.selected {
            let row = selected
                .get(id)
                .context("Selected obligation is missing.")?;
            ensure!(
                seen.insert(id) && row.decision == "include" && row.supported(),
                "Invalid selection {id}."
            );
            let key = row.family_key();
            let rows = groups.entry(key.clone()).or_default();
            if rows.is_empty() {
                order.push(key);
            }
            rows.push((*row).clone());
        }
        ensure!(
            order.len() <= plan.budget.max_cases,
            "Selection exceeds the case budget."
        );
        self.source_revision = plan.source_revision.clone();
        self.gaps.clear();
        let mut pending = Vec::new();
        for key in order {
            let mut rows = groups.remove(&key).unwrap();
            rows.sort_by(|a, b| a.id.cmp(&b.id));
            let task = rows[0].suite.trim();
            ensure!(!task.is_empty(), "Selected obligation has no suite.");
            let mut work = Assignment {
                id: format!("case-{}", &key[..16]),
                suite_id: task_id(task, suites)?,
                revision: 1,
                obligations: rows,
            };
            match self.existing(&mut work, cases, revise) {
                Ok(true) => pending.push(work),
                Ok(false) => {}
                Err(e) => self.gaps.push(work.gap(&e.to_string())),
            }
        }
        Ok(pending)
    }

    fn existing(
        &self,
        work: &mut Assignment,
        cases: &BTreeMap<String, Case>,
        revise: bool,
    ) -> Result<bool> {
        let ids: BTreeSet<_> = work.obligations.iter().map(|o| &o.id).collect();
        let mut owners = cases
            .values()
            .filter(|c| c.id == work.id || c.obligation_ids.iter().any(|id| ids.contains(id)));
        let Some(case) = owners.next() else {
            ensure!(
                !self.families.contains_key(&work.id),
                "Case removed. Review before recreating it."
            );
            return Ok(true);
        };
        ensure!(
            owners.next().is_none() && case.obligation_ids.iter().all(|id| ids.contains(id)),
            "Existing cases overlap. Review grouping before changing them."
        );
        work.id.clone_from(&case.id);
        work.suite_id.clone_from(&case.suite_id);
        let saved = self
            .families
            .get(&case.id)
            .context("Existing case is user-managed. Confirm its check links.")?;
        ensure!(
            saved.case_digest == digest(case)?,
            "Case changed outside this stage. Confirm its check links."
        );
        if !revise && saved.input_digest == inputs(&work.obligations)? {
            return Ok(false);
        }
        work.revision = case
            .revision
            .checked_add(1)
            .context("Case revision overflow.")?;
        Ok(true)
    }

    /// Store the links only after the saved case has passed validation.
    pub fn record(&mut self, work: &Assignment, case: &Case, links: Vec<Link>) -> Result<()> {
        self.families.insert(
            case.id.clone(),
            Family {
                revision: case.revision,
                case_digest: digest(case)?,
                input_digest: inputs(&work.obligations)?,
                links,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_planner::select;

    fn item(row: &str) -> Obligation {
        Obligation {
            suite: "Read file".into(),
            operation_id: "read".into(),
            decision: "include".into(),
            method: "example".into(),
            implementation: "direct".into(),
            observations: vec!["return".into()],
            variant: row.into(),
            estimate_secs: Some(5),
            expected: "Data".into(),
            ..Default::default()
        }
    }

    #[test]
    fn share_a_procedure_and_respect_scope_selection() {
        let over = Obligation {
            operation_id: "list".into(),
            estimate_secs: Some(500),
            ..item("missing")
        };
        let plan = select(
            "s",
            "r",
            2,
            10,
            vec![item("one"), item("two"), over],
            vec![],
        );
        let mut index = Design::new("s".into());
        let mut work = index
            .pending(&plan, &BTreeMap::new(), &BTreeMap::new(), false)
            .unwrap();
        assert_eq!(work.len(), 1);
        let job = work.pop().unwrap();
        assert_eq!(job.obligations.len(), 2);
        assert!(job.suite_id.starts_with("read-file-"));
        let mut wrong = plan.clone();
        wrong.selected.pop();
        assert!(
            index
                .pending(&wrong, &BTreeMap::new(), &BTreeMap::new(), false)
                .is_err()
        );
    }

    #[test]
    fn keep_user_changes_and_only_revise_affected_cases() {
        let mut plan = select("s", "r", 1, 10, vec![item("one")], vec![]);
        let mut index = Design::new("s".into());
        let empty = BTreeMap::new();
        let job = index
            .pending(&plan, &BTreeMap::new(), &empty, false)
            .unwrap()
            .pop()
            .unwrap();
        let case: Case = serde_json::from_value(serde_json::json!({
            "schema_version":1,"revision":1,"id":job.id,"suite_id":job.suite_id,
            "title":"Read file","obligation_ids":plan.selected
        }))
        .unwrap();
        index.record(&job, &case, vec![]).unwrap();
        let mut cases = BTreeMap::from([(job.id.clone(), case)]);
        plan.obligations[0].estimate_secs = Some(3);
        assert!(
            index
                .pending(&plan, &cases, &empty, false)
                .unwrap()
                .is_empty()
        );
        assert!(index.gaps.is_empty());
        plan.obligations[0].expected = "Other".into();
        let revision = index
            .pending(&plan, &cases, &empty, false)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(revision.id, job.id);
        assert_eq!(revision.revision, 2);
        cases.get_mut(&job.id).unwrap().title = "User edit".into();
        assert!(
            index
                .pending(&plan, &cases, &empty, true)
                .unwrap()
                .is_empty()
        );
        assert!(index.gaps[0].contains("Case changed"));
        assert!(index.gaps[0].contains(&plan.selected[0]));
    }
}
