use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Suite};
use airstrike_harness::Stage;
use airstrike_planner::{Obligation, Plan};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Assignment, Link};

pub const DESIGN_PATH: &str = "inventories/design.json";

/// Index validated design links separately from review status. Protect a
/// reviewer's edits, including when a rename leaves the links valid.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub schema_version: u32,
    pub source_revision: String,
    families: BTreeMap<String, Family>,
    #[serde(default)]
    pub(crate) procedures: BTreeMap<String, String>,
    #[serde(
        default,
        alias = "journey_review",
        deserialize_with = "reviewed",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(crate) reviewed_groups: BTreeSet<String>,
    pub gaps: Vec<String>,
}

// The old single digest covered cases that might never have reached a
// reviewer. Only per-group digests can suppress a new review.
fn reviewed<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(_) => Ok(BTreeSet::new()),
        v => serde_json::from_value(v).map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Family {
    revision: u32,
    case_digest: String,
    #[serde(default)]
    behavior_digest: String,
    #[serde(default)]
    user_managed: bool,
    input_digest: String,
    links: Vec<Link>,
}

pub(crate) fn digest(record: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(record)?)))
}

// A title change does not change any action. Keep every other field,
// including variant and check IDs, ordering, references and expected values.
fn behavior(case: &Case) -> Result<String> {
    let mut record = case.clone();
    record.title.clear();
    record.revision = 0;
    digest(&record)
}

fn inputs(obligations: &[Obligation]) -> Result<String> {
    // Agent cost estimates and bookkeeping changes do not alter a design.
    digest(
        &obligations
            .iter()
            .map(|o| {
                (
                    &o.id,
                    o.identity(),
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
    fn verify_inputs(&self, saved: &Family) -> Result<()> {
        ensure!(
            inputs(&self.obligations)? == saved.input_digest,
            "Scope selection or expectations have changed."
        );
        Ok(())
    }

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
    pub fn load(ctx: &Stage) -> Result<Self> {
        if ctx.list("inventories")?.iter().any(|p| p == DESIGN_PATH) {
            ctx.json(DESIGN_PATH)
        } else {
            Ok(Self::new(ctx.project.source_revision.clone()))
        }
    }

    pub fn new(source_revision: String) -> Self {
        Self {
            schema_version: 1,
            source_revision,
            families: BTreeMap::new(),
            procedures: BTreeMap::new(),
            reviewed_groups: BTreeSet::new(),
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
            match self.existing(&mut work, cases, &seen, revise) {
                Ok(true) => pending.push(work),
                Ok(false) => {
                    if let Some(case) = cases.get(&work.id) {
                        self.note_questions(&work, case);
                    }
                }
                Err(e) => self.gaps.push(work.gap(&e.to_string())),
            }
        }
        Ok(pending)
    }

    fn existing(
        &mut self,
        work: &mut Assignment,
        cases: &BTreeMap<String, Case>,
        selected: &BTreeSet<&String>,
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
        // A new plan can narrow a generated family. Stop if another active
        // assignment also owns part of the previous family.
        ensure!(
            owners.next().is_none()
                && case
                    .obligation_ids
                    .iter()
                    .all(|id| !selected.contains(id) || ids.contains(id)),
            "Existing cases overlap. Review grouping before changing them."
        );
        work.id.clone_from(&case.id);
        work.suite_id.clone_from(&case.suite_id);
        work.revision = case.revision;
        let saved = self
            .families
            .get_mut(&case.id)
            .context("Existing case is user-managed. Confirm its check links.")?;
        let same_plan = saved.input_digest == inputs(&work.obligations)?;
        let current = digest(case)?;
        if saved.case_digest != current {
            ensure!(
                same_plan
                    && case.revision > saved.revision
                    && saved.behavior_digest == behavior(case)?,
                "Case changed outside this stage. Confirm its check links."
            );
            work.validate_case(case, &saved.links)?;
            // Refresh the derived links only. A new revision still needs new
            // executable bindings and separate user acceptance.
            saved.revision = case.revision;
            saved.case_digest = current;
            saved.user_managed = true;
            return Ok(false);
        }
        if saved.user_managed {
            ensure!(
                same_plan,
                "Scope changed for a user-managed case. Confirm its check links."
            );
            work.validate_case(case, &saved.links)?;
            return Ok(false);
        }
        // A saved draft can predate a required observation in this method.
        // Only generated records can be revised on a retry.
        if !revise && same_plan && work.validate_case(case, &saved.links).is_ok() {
            return Ok(false);
        }
        work.revision = case
            .revision
            .checked_add(1)
            .context("Case revision overflow.")?;
        Ok(true)
    }

    fn selection(&self, case: &Case, plan: &Plan) -> Result<Assignment> {
        ensure!(
            self.schema_version == 1
                && plan.schema_version == 1
                && self.source_revision == plan.source_revision
                && plan.catalog_version == airstrike_methods::VERSION,
            "The design index and plan snapshots differ. Run Describe for this plan."
        );
        let ids: BTreeSet<_> = case.obligation_ids.iter().collect();
        let mut rows: Vec<_> = plan
            .obligations
            .iter()
            .filter(|o| ids.contains(&o.id))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        ensure!(
            !ids.is_empty()
                && rows.len() == ids.len()
                && rows.iter().map(|o| &o.id).collect::<BTreeSet<_>>() == ids
                && rows.iter().all(|o| o.selected
                    && o.decision == "include"
                    && plan.selected.iter().filter(|id| **id == o.id).count() == 1),
            "Each case obligation must be selected exactly once in the current plan."
        );
        Ok(Assignment {
            id: case.id.clone(),
            suite_id: case.suite_id.clone(),
            revision: case.revision,
            obligations: rows,
        })
    }

    /// Show old IDs to a reviewer only. They can reference deleted checks,
    /// changed expectations or obligations from an earlier scope.
    pub fn suggested_links(&self, case_id: &str) -> &[Link] {
        self.families.get(case_id).map_or(&[], |f| &f.links)
    }

    /// Save a human's explicit mapping for this exact case and scope. The
    /// caller must load both and validate pinned assets at the reviewed Git
    /// revision. This never accepts a case for release.
    pub fn confirm_links(&mut self, case: &Case, plan: &Plan, links: Vec<Link>) -> Result<()> {
        let job = self.selection(case, plan)?;
        if let Some(old) = self.families.get(&case.id) {
            ensure!(
                case.revision > old.revision
                    || (case.revision == old.revision && digest(case)? == old.case_digest),
                "Save the changed case at a new revision before confirming links."
            );
        }
        job.validate_case(case, &links)?;
        self.store(&job, case, links, true)
    }

    /// Human drafts can precede link review. For an indexed family, stable
    /// obligation IDs alone cannot establish that its expectations still apply.
    pub fn verify_draft_inputs(&self, case: &Case, plan: &Plan) -> Result<()> {
        if let Some(saved) = self.families.get(&case.id) {
            self.selection(case, plan)?.verify_inputs(saved)?;
        }
        Ok(())
    }

    /// A release report may use links only for the exact frozen case and plan.
    /// A missing or stale index is never proof of a passing check.
    pub fn verified_links(&self, case: &Case, plan: &Plan) -> Result<&[Link]> {
        let job = self.selection(case, plan)?;
        let saved = self
            .families
            .get(&case.id)
            .context("No links for this case.")?;
        ensure!(
            saved.revision == case.revision && saved.case_digest == digest(case)?,
            "The indexed case revision or content has changed."
        );
        job.verify_inputs(saved)?;
        job.validate_case(case, &saved.links)?;
        Ok(&saved.links)
    }

    fn note_questions(&mut self, work: &Assignment, case: &Case) {
        for question in &case.open_questions {
            self.gaps.push(work.gap(&format!(
                "Open question. {}",
                airstrike_discovery::redact(question)
            )));
        }
    }

    /// Store the links only after the saved case has passed validation.
    pub fn record(&mut self, work: &Assignment, case: &Case, links: Vec<Link>) -> Result<()> {
        self.store(work, case, links, false)
    }

    fn store(
        &mut self,
        work: &Assignment,
        case: &Case,
        links: Vec<Link>,
        user_managed: bool,
    ) -> Result<()> {
        let family = Family {
            revision: case.revision,
            case_digest: digest(case)?,
            behavior_digest: behavior(case)?,
            user_managed,
            input_digest: inputs(&work.obligations)?,
            links,
        };
        if user_managed {
            // Clear this assignment's old review gap. Keep other cases, missing
            // journeys and questions still present in this revision visible.
            let prefix = work.gap("");
            self.gaps.retain(|gap| !gap.starts_with(&prefix));
        }
        self.note_questions(work, case);
        self.families.insert(case.id.clone(), family);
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
    fn release_links_require_the_same_snapshot_check_and_effect() {
        let (mut job, record, link) = crate::family::tests::fixture();
        let case = Case::parse(&record.to_string()).unwrap();
        job.obligations[0].decision = "include".into();
        let mut plan = select("s", "r", 1, 20, vec![], vec![]);
        plan.obligations = job.obligations.clone();
        plan.selected = case.obligation_ids.clone();
        let mut index = Design::new("s".into());
        assert!(index.verified_links(&case, &plan).is_err());
        index.record(&job, &case, vec![link.clone()]).unwrap();
        assert_eq!(index.verified_links(&case, &plan).unwrap(), [link]);
        let mut edited = case.clone();
        edited.title = "changed".into();
        assert!(index.verified_links(&edited, &plan).is_err());
        edited = case.clone();
        edited.revision += 1;
        assert!(index.verified_links(&edited, &plan).is_err());
        let mut changed = plan.clone();
        changed.source_revision = "s2".into();
        assert!(index.verified_links(&case, &changed).is_err());
        changed = plan.clone();
        changed.obligations[0].expected = "new result".into();
        assert!(index.verified_links(&case, &changed).is_err());
        changed = plan.clone();
        changed.obligations[0].actor = "Another operator".into();
        assert!(index.verified_links(&case, &changed).is_err());
        changed = plan.clone();
        changed.selected.clear();
        assert!(index.verified_links(&case, &changed).is_err());
        let family = index.families.get_mut(&case.id).unwrap();
        family.links[0].check_ids = vec!["removed".into()];
        assert!(index.verified_links(&case, &plan).is_err());
    }

    #[test]
    fn narrow_an_unedited_family_but_hold_a_split_between_active_assignments() {
        let mut index = Design::new("s".into());
        let plan = select("s", "r", 1, 10, vec![item("owner"), item("viewer")], vec![]);
        let empty = BTreeMap::new();
        let job = index
            .pending(&plan, &BTreeMap::new(), &empty, false)
            .unwrap()
            .pop()
            .unwrap();
        let case: Case = serde_json::from_value(serde_json::json!({
            "schema_version":1,"revision":1,"id":job.id,"suite_id":job.suite_id,
            "title":"Read a file","obligation_ids":plan.selected
        }))
        .unwrap();
        index.record(&job, &case, vec![]).unwrap();
        let cases = BTreeMap::from([(case.id.clone(), case)]);
        let owner = item("owner");
        let mut viewer = item("viewer");
        viewer.decision = "exclude".into();
        let reduced = select("s", "r", 1, 10, vec![owner.clone(), viewer.clone()], vec![]);
        let next = index
            .pending(&reduced, &cases, &empty, false)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(next.id, job.id);
        assert_eq!(next.revision, 2);
        assert_eq!(next.obligations.len(), 1);
        assert_eq!(next.obligations[0].variant, "owner");
        assert!(index.gaps.is_empty());
        viewer.decision = "include".into();
        viewer.boundary = "Different component".into();
        let split = select("s", "r", 2, 20, vec![owner, viewer], vec![]);
        assert!(
            index
                .pending(&split, &cases, &empty, false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(index.gaps.len(), 2);
    }

    #[test]
    fn revalidate_renames_but_await_review_for_behavior_changes() {
        let (mut job, record, mut link) = crate::family::tests::fixture();
        let mut case = Case::parse(&record.to_string()).unwrap();
        let plan = select(
            "s",
            "r",
            1,
            10,
            vec![Obligation {
                suite: "Files".into(),
                implementation: "cli".into(),
                observations: vec!["output".into()],
                ..item("viewer")
            }],
            vec![],
        );
        job.obligations.clone_from(&plan.obligations);
        case.obligation_ids.clone_from(&plan.selected);
        link.obligation_id.clone_from(&plan.selected[0]);
        let mut index = Design::new("s".into());
        index.record(&job, &case, vec![link]).unwrap();
        case.title = "User title".into();
        case.revision += 1;
        assert!(index.verified_links(&case, &plan).is_err());
        for revise in [false, true] {
            let cases = BTreeMap::from([(case.id.clone(), case.clone())]);
            assert!(
                index
                    .pending(&plan, &cases, &BTreeMap::new(), revise)
                    .unwrap()
                    .is_empty()
            );
            assert!(index.gaps.is_empty());
            index.verified_links(&case, &plan).unwrap();
        }
        case.steps[1].checks[0].expected = Some(serde_json::json!("changed"));
        case.revision += 1;
        let cases = BTreeMap::from([(case.id.clone(), case.clone())]);
        assert!(
            index
                .pending(&plan, &cases, &BTreeMap::new(), true)
                .unwrap()
                .is_empty()
        );
        assert_eq!(index.gaps.len(), 1);
        assert!(index.verified_links(&case, &plan).is_err());
        index.verify_draft_inputs(&case, &plan).unwrap();

        let suggested = index.suggested_links(&case.id).to_vec();
        index.gaps.push("Another case needs review.".into());
        index
            .confirm_links(&case, &plan, suggested.clone())
            .unwrap();
        assert_eq!(index.gaps, ["Another case needs review."]);
        assert_eq!(index.verified_links(&case, &plan).unwrap(), suggested);
        let mut changed = plan.clone();
        changed.obligations[0].expected = "Another result".into();
        assert!(index.verified_links(&case, &changed).is_err());
        assert!(
            index
                .pending(&changed, &cases, &BTreeMap::new(), true)
                .unwrap()
                .is_empty()
        );
        assert_eq!(index.gaps.len(), 1);
        assert!(index.verified_links(&case, &changed).is_err());
        index
            .confirm_links(&case, &changed, suggested.clone())
            .unwrap();
        assert!(index.gaps.is_empty());
        assert_eq!(index.verified_links(&case, &changed).unwrap(), suggested);
    }

    #[test]
    fn confirm_only_explicit_links_for_the_reviewed_user_case_and_selection() {
        let (job, record, link) = crate::family::tests::fixture();
        let mut case = Case::parse(&record.to_string()).unwrap();
        case.fixtures.insert("viewer".into(), "v1".into());
        let mut plan = select("s", "r", 1, 20, vec![], vec![]);
        plan.obligations = job.obligations;
        plan.obligations[0].decision = "include".into();
        plan.selected = case.obligation_ids.clone();
        let mut index = Design::new("s".into());
        assert!(index.suggested_links(&case.id).is_empty());
        let links = vec![link];
        index.confirm_links(&case, &plan, links.clone()).unwrap();
        assert_eq!(index.verified_links(&case, &plan).unwrap(), links);
        let prior = index.clone();
        case.steps[0].checks[0].id = "refusal".into();
        assert!(index.verified_links(&case, &plan).is_err());
        let mut updated = links.clone();
        updated[0].check_ids[0] = "refusal".into();
        assert!(index.confirm_links(&case, &plan, updated.clone()).is_err());
        case.revision += 1;
        assert!(index.confirm_links(&case, &plan, vec![]).is_err());
        assert!(index.confirm_links(&case, &plan, links.clone()).is_err());
        let mut twice = updated.clone();
        twice[0].variant_ids.push("viewer".into());
        assert!(index.confirm_links(&case, &plan, twice).is_err());
        let mut stale = plan.clone();
        stale.source_revision = "another".into();
        assert!(index.confirm_links(&case, &stale, updated.clone()).is_err());
        stale = plan.clone();
        stale.selected.clear();
        assert!(index.confirm_links(&case, &stale, updated.clone()).is_err());
        assert_eq!(index, prior);
        assert_eq!(index.suggested_links(&case.id), links);
        index.confirm_links(&case, &plan, updated.clone()).unwrap();
        assert_eq!(index.verified_links(&case, &plan).unwrap(), updated);
    }

    fn saved_case(job: &Assignment) -> (Case, Link) {
        let (_, record, mut link) = crate::family::tests::fixture();
        let mut case = Case::parse(&record.to_string()).unwrap();
        let row = &job.obligations[0];
        case.id.clone_from(&job.id);
        case.suite_id.clone_from(&job.suite_id);
        case.revision = job.revision;
        case.method.clone_from(&row.method);
        case.implementation.clone_from(&row.implementation);
        case.obligation_ids = vec![row.id.clone()];
        link.obligation_id.clone_from(&row.id);
        (case, link)
    }

    #[test]
    fn retry_an_obsolete_generated_design_without_replacing_user_edits() {
        let plan = select(
            "s",
            "r",
            1,
            10,
            vec![Obligation {
                method: "schedule".into(),
                ..item("viewer")
            }],
            vec![],
        );
        let mut index = Design::new("s".into());
        let empty = BTreeMap::new();
        let job = index
            .pending(&plan, &BTreeMap::new(), &empty, false)
            .unwrap()
            .pop()
            .unwrap();
        let (mut case, link) = saved_case(&job);
        case.parameters = serde_json::from_value(
            airstrike_methods::method("schedule")
                .unwrap()
                .example
                .clone(),
        )
        .unwrap();
        // A previous catalog accepted this schedule without the two signals.
        index.record(&job, &case, vec![link]).unwrap();
        let cases = BTreeMap::from([(job.id.clone(), case.clone())]);
        assert!(index.verified_links(&case, &plan).is_err());
        let pending = index.pending(&plan, &cases, &empty, false).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, case.id);
        assert_eq!(pending[0].revision, case.revision + 1);
        index.families.get_mut(&case.id).unwrap().user_managed = true;
        assert!(
            index
                .pending(&plan, &cases, &empty, false)
                .unwrap()
                .is_empty()
        );
        assert!(index.gaps.iter().any(|g| g.contains("pause")));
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
        let (case, link) = saved_case(&job);
        index.record(&job, &case, vec![link]).unwrap();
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
