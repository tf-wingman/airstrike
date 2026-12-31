//! Optional review turns can see related cases from different assignments.
//! It may propose procedures only. Every source case stays immutable.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, PROCEDURE_SCHEMA, Procedure, ProcedureStep};
use airstrike_harness::{Stage, ordered};
use airstrike_planner::Plan;
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::delivery::{Delivery, public_record};
use crate::inventory::digest;

mod handoffs;

const INSTRUCTIONS: &str = include_str!("linking.md");
const CASE_BYTES: usize = 96_000;

/// A change of revision, title or handoff wording does not create a second
/// user task. A different variant or step sequence can.
pub(crate) fn chain(p: &Procedure) -> Result<String> {
    sequence(&p.steps)
}

fn sequence(steps: &[ProcedureStep]) -> Result<String> {
    digest(
        &steps
            .iter()
            .map(|s| (&s.case_id, &s.variant_id, &s.step_id))
            .collect::<Vec<_>>(),
    )
}

/// A procedure already requires final cleanup. Repeating that cleanup as
/// an unchecked last step does not add a second behavior to test. Keep the
/// actual steps and the stored ID intact, including all checked cleanup.
fn reviewed_actions(p: &Procedure, cases: &BTreeMap<String, Case>) -> Result<String> {
    let mut steps = p.steps.as_slice();
    while let Some((last, rest)) = steps.split_last() {
        let step = cases
            .get(&last.case_id)
            .filter(|c| c.revision == last.revision)
            .and_then(|c| c.steps.iter().find(|s| s.id == last.step_id));
        if !step.is_some_and(|s| s.cleanup && s.checks.is_empty()) {
            break;
        }
        steps = rest;
    }
    sequence(steps)
}

pub(crate) fn linked_id(signature: &str) -> String {
    format!("journey-link-{}", &signature[..16])
}

#[derive(Default)]
struct Review {
    key: String,
    cases: Vec<Case>,
    stale: BTreeMap<String, Procedure>,
    known: BTreeMap<String, String>,
}

impl Review {
    fn collect(ctx: &Stage, plan: &Plan, delivery: &Delivery) -> Result<Self> {
        let active: BTreeMap<_, _> = delivery
            .cases
            .iter()
            .filter(|(_, c)| {
                delivery.index.verified_links(c, plan).is_ok() && public_record(*c).is_ok()
            })
            .collect();
        let mut review = Self::default();
        let mut candidates = BTreeSet::new();
        let paths: BTreeSet<_> = ctx
            .list("procedures")?
            .into_iter()
            .chain(
                delivery
                    .output
                    .files
                    .keys()
                    .filter(|p| p.starts_with("procedures/"))
                    .cloned(),
            )
            .collect();
        for path in paths {
            let record = match delivery.output.files.get(&path) {
                Some(s) => serde_json::from_str::<Procedure>(s)?,
                None => match ctx.json::<Procedure>(&path) {
                    Ok(p) if path == format!("procedures/{}.json", p.id) => p,
                    _ => continue,
                },
            };
            review.known.insert(
                reviewed_actions(&record, &delivery.cases)?,
                record.id.clone(),
            );
            // An edited or removed procedure belongs to its author. A
            // narrowed plan must not draw an excluded case back into scope.
            if record.steps.iter().all(|s| active.contains_key(&s.case_id))
                && record
                    .steps
                    .iter()
                    .any(|s| active[&s.case_id].revision != s.revision)
                && delivery.index.procedures.get(&record.id) == Some(&digest(&record)?)
                && public_record(&record).is_ok()
            {
                candidates.extend(record.steps.iter().map(|s| s.case_id.clone()));
                review.stale.insert(record.id.clone(), record);
            }
        }

        // A write and its next reader can each be an example in a separate
        // suite. The full-record reviewer must establish a real handoff.
        if let Some(first) = active.values().next()
            && active.values().any(|other| {
                first.operation != other.operation || first.implementation != other.implementation
            })
        {
            candidates.extend(active.keys().map(|id| (*id).clone()));
        }
        review.cases = candidates
            .into_iter()
            .map(|id| active[&id].clone())
            .collect();
        review.key = digest(&review.cases)?;
        Ok(review)
    }

    /// Keep each complete record in the assignment. Give existing journeys
    /// all their source cases together even if they span different suites.
    fn groups(&self, gaps: &mut Vec<String>) -> Result<Vec<Self>> {
        let mut groups = Vec::new();
        for (id, p) in &self.stale {
            let cases: Vec<_> = self
                .cases
                .iter()
                .filter(|c| p.steps.iter().any(|s| c.id == s.case_id))
                .cloned()
                .collect();
            if serde_json::to_vec(&cases)?.len() <= CASE_BYTES
                && serde_json::to_vec(p)?.len() <= 12_000
            {
                groups.push(Self {
                    key: digest(&(p, &cases))?,
                    cases,
                    stale: BTreeMap::from([(id.clone(), p.clone())]),
                    ..Self::default()
                });
            }
        }
        let mut ordered: Vec<_> = self.cases.iter().collect();
        ordered.sort_by_key(|c| (&c.suite_id, c.method != "workflow", &c.id));
        let mut bytes = 2;
        let mut pending = Vec::new();
        let mut batches = Vec::new();
        for case in ordered {
            let size = serde_json::to_vec(case)?.len() + 1;
            if size + 2 > CASE_BYTES {
                gaps.push(format!(
                    "{} exceeds the procedure review input limit.",
                    case.id
                ));
                continue;
            }
            if bytes + size > CASE_BYTES {
                batches.push(std::mem::take(&mut pending));
                bytes = 2;
            }
            bytes += size;
            pending.push(case.clone());
        }
        if !pending.is_empty() {
            batches.push(pending);
        }
        for mut cases in batches {
            // A final case on its own has no other action to connect.
            if let [single] = cases.as_slice() {
                let peer = self
                    .cases
                    .iter()
                    .filter(|c| c.id != single.id)
                    .filter(|c| {
                        serde_json::to_vec(&[single, c]).is_ok_and(|b| b.len() <= CASE_BYTES)
                    })
                    .min_by_key(|c| (c.suite_id != single.suite_id, c.method != "workflow"));
                let Some(peer) = peer else {
                    gaps.push(format!(
                        "{} could not fit with another case for procedure review.",
                        single.id
                    ));
                    continue;
                };
                cases.push(peer.clone());
            }
            groups.push(Self {
                key: digest(&cases)?,
                cases,
                ..Self::default()
            });
        }
        Ok(groups)
    }

    fn apply(&mut self, ctx: &Stage, delivery: &mut Delivery, raw: &str) -> Result<()> {
        let mut proposal: Procedure = serde_json::from_str(raw)?;
        let signature = reviewed_actions(&proposal, &delivery.cases)?;
        let sources = |p: &Procedure| {
            p.steps
                .iter()
                .map(|s| s.case_id.clone())
                .collect::<BTreeSet<_>>()
        };
        if proposal.id == "new" {
            ensure!(
                sources(&proposal).len() >= 2,
                "A new link needs distinct cases."
            );
            if self.known.contains_key(&signature) {
                return Ok(());
            }
            proposal.id = linked_id(&chain(&proposal)?);
            ensure!(
                !delivery.index.procedures.contains_key(&proposal.id),
                "Preserved earlier procedure."
            );
        } else {
            let previous = self
                .stale
                .get(&proposal.id)
                .context("Unassigned procedure.")?;
            ensure!(
                sources(&proposal) == sources(previous),
                "Keep the original source cases."
            );
            ensure!(
                self.known
                    .get(&signature)
                    .is_none_or(|id| id == &proposal.id),
                "Duplicate procedure."
            );
        }
        ensure!(
            proposal.steps.len() >= 2,
            "A procedure needs multiple steps."
        );
        // Resolves exact pins, state transitions, bindings and cleanup, and
        // checks that the writer can consume the resulting independent case.
        proposal.execution_case(&self.cases)?;
        let id = proposal.id.clone();
        delivery.save_procedure(ctx, proposal)?;
        self.stale.remove(&id);
        self.known.insert(signature, id);
        Ok(())
    }

    fn accept(&mut self, ctx: &Stage, delivery: &mut Delivery, records: Vec<String>) {
        let mut valid = records.len() <= 4;
        for raw in records.iter().take(4) {
            if let Err(error) = self.apply(ctx, delivery, raw) {
                valid = false;
                delivery
                    .index
                    .gaps
                    .push(format!("Procedure link omitted. {error:#}"));
            }
        }
        if valid {
            delivery.index.reviewed_groups.insert(self.key.clone());
        }
    }

    async fn ask(&self, ctx: &Stage, item: &str) -> Result<Vec<String>> {
        let offered: Vec<_> = self.stale.values().collect();
        let schema = json!({"type":"object","additionalProperties":false,"required":["procedures"],
            "properties":{"procedures":{"type":"array","items":{"type":"string"}}}});
        let result = ctx
            .ask(
                item,
                INSTRUCTIONS,
                &json!({"procedure_schema":serde_json::from_str::<Value>(PROCEDURE_SCHEMA)?}),
                &json!({"cases":self.cases,"stale":offered}),
                &schema,
            )
            .await?;
        Ok(serde_json::from_value(result["procedures"].clone())?)
    }

    async fn review_groups(
        &mut self,
        ctx: &Stage,
        delivery: &mut Delivery,
        groups: &mut [Review],
        label: &str,
    ) -> Result<()> {
        let pending: Vec<_> = groups
            .iter_mut()
            .filter(|g| !delivery.index.reviewed_groups.contains(&g.key))
            .collect();
        let total = pending.len();
        let mut jobs = ordered(
            ctx.project.parallel,
            pending.into_iter().take(ctx.remaining()).enumerate().map(
                |(index, group)| async move {
                    let item = format!("{label} {} of {total}", index + 1);
                    let reply = group.ask(ctx, &item).await;
                    (group, reply)
                },
            ),
        );
        while let Some((group, response)) = jobs.next().await {
            ensure!(!ctx.stopped(), "Procedure review stopped.");
            if let Ok(records) = response {
                group.known = std::mem::take(&mut self.known);
                group.accept(ctx, delivery, records);
                self.known = std::mem::take(&mut group.known);
            }
        }
        Ok(())
    }
}

pub(crate) async fn review(ctx: &Stage, plan: &Plan, delivery: &mut Delivery) -> Result<()> {
    let mut review = Review::collect(ctx, plan, delivery)?;
    if review.cases.len() >= 2 || !review.stale.is_empty() {
        let mut groups = review.groups(&mut delivery.index.gaps)?;
        let mut keys: BTreeSet<_> = groups.iter().map(|g| g.key.clone()).collect();
        let renewals = groups.partition_point(|g| !g.stale.is_empty());
        review
            .review_groups(ctx, delivery, &mut groups, "procedure group")
            .await?;
        handoffs::review(ctx, delivery, &mut review, &groups[renewals..], &mut keys).await?;
        delivery
            .index
            .reviewed_groups
            .retain(|key| keys.contains(key));
        let missing = keys.len() - delivery.index.reviewed_groups.len();
        if missing > 0 {
            delivery.index.gaps.push(format!(
                "Procedure review incomplete for {missing} groups. Check limits, rejected links and workflow events."
            ));
        }
    }
    for id in review.stale.keys() {
        if delivery
            .output
            .files
            .contains_key(&format!("procedures/{id}.json"))
        {
            continue;
        }
        delivery.index.gaps.push(format!(
            "Procedure {id} still references an older case revision."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        family::tests::fixture,
        prompt::{Draft, Response, Task},
    };
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use airstrike_planner::SCOPE_PATH;
    use std::{fs, path::Path};
    use tokio::sync::mpsc;

    fn context(path: &Path, turns: usize) -> Stage {
        context_with_events(path, turns, mpsc::unbounded_channel().0)
    }

    fn context_with_events(
        path: &Path,
        turns: usize,
        events: mpsc::UnboundedSender<airstrike_harness::Event>,
    ) -> Stage {
        Stage::new(
            "describe",
            Project {
                max_cases: 2,
                ..Default::default()
            },
            None,
            path.into(),
            String::new(),
            Value::Null,
            Client::new(path).program(path.join("no-model")),
            turns,
            events,
        )
    }

    fn pair(ctx: &Stage) -> (Plan, Delivery) {
        let mut plan = airstrike_planner::select("", "", 2, 20, vec![], vec![]);
        let mut delivery = Delivery::open(ctx).unwrap();
        // Deliberately deliver two separate designer responses. Each turn
        // gets one family and cannot reference the other one's actions.
        for id in ["rename", "inspect"] {
            let (mut job, mut case, mut link) = fixture();
            job.id = id.into();
            let row = &mut job.obligations[0];
            row.id = format!("observe-{id}");
            row.operation_id = id.into();
            row.suite = "Files".into();
            row.observations = vec!["output".into()];
            row.decision = "include".into();
            link.obligation_id.clone_from(&row.id);
            case["id"] = json!(id);
            case["operation"] = json!(id);
            case["obligation_ids"] = json!([row.id]);
            plan.selected.push(row.id.clone());
            plan.obligations.push(row.clone());
            let reply = Response {
                drafts: vec![Draft {
                    case_id: id.into(),
                    record: case.to_string(),
                    links: vec![link],
                    gap: String::new(),
                }],
                procedures: vec![],
                suites: vec![Task {
                    suite_id: "files".into(),
                    purpose: "Protect file names".into(),
                    setup: "Private file".into(),
                    boundary: "CLI".into(),
                }],
            };
            assert!(delivery.receive(&[job], reply).is_empty());
        }
        (plan, delivery)
    }

    fn proposal() -> String {
        json!({
            "schema_version":1,"id":"new","revision":1,"title":"Check a refused rename",
            "interface":"CLI","setup":"Private Notes file","cleanup":"Remove file","outcome":"Name unchanged",
            "steps":[
                {"case_id":"rename","revision":2,"variant_id":"viewer","step_id":"rename","before":"ready","after":"refused"},
                {"case_id":"inspect","revision":2,"variant_id":"viewer","step_id":"read","before":"refused","after":"verified"}
            ]
        }).to_string()
    }

    fn save(ctx: &Stage, plan: &Plan, delivery: Delivery) -> Procedure {
        let out = delivery.finish(ctx).unwrap();
        assert!(out.gaps.is_empty(), "{:?}", out.gaps);
        let mut procedures = vec![];
        for (name, data) in out.files {
            let path = ctx.tests.join(&name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &data).unwrap();
            if name.starts_with("procedures/") {
                procedures.push(serde_json::from_str(&data).unwrap());
            }
        }
        fs::create_dir_all(ctx.tests.join("scope")).unwrap();
        fs::write(
            ctx.tests.join(SCOPE_PATH),
            serde_json::to_vec(plan).unwrap(),
        )
        .unwrap();
        assert_eq!(procedures.len(), 1);
        procedures.pop().unwrap()
    }

    #[tokio::test]
    async fn a_failed_review_names_the_group_after_family_drafting() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctx = context_with_events(tmp.path(), 1, tx);
        let (plan, mut delivery) = pair(&ctx);
        review(&ctx, &plan, &mut delivery).await.unwrap();
        assert!(matches!(
            rx.try_recv(),
            Ok(airstrike_harness::Event::Failed { item, .. }) if item == "procedure group 1 of 1"
        ));
    }

    #[tokio::test]
    async fn skip_a_cross_batch_search_without_a_turn_for_the_full_record_review() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 1);
        let (plan, mut delivery) = pair(&ctx);
        let mut reviewer = Review::collect(&ctx, &plan, &delivery).unwrap();
        let groups: Vec<_> = reviewer
            .cases
            .iter()
            .map(|c| Review {
                cases: vec![c.clone()],
                ..Review::default()
            })
            .collect();
        let mut keys = BTreeSet::new();
        handoffs::review(&ctx, &mut delivery, &mut reviewer, &groups, &mut keys)
            .await
            .unwrap();
        assert_eq!(keys.len(), 1);
        assert!(delivery.index.reviewed_groups.is_empty());
        assert_eq!(ctx.spent(), 0);

        // Completed reviews use no agent turns on the same inputs.
        delivery.index.reviewed_groups = keys;
        let ctx = context(tmp.path(), 2);
        let mut keys = BTreeSet::new();
        handoffs::review(&ctx, &mut delivery, &mut reviewer, &groups, &mut keys)
            .await
            .unwrap();
        assert_eq!(keys, delivery.index.reviewed_groups);
        assert_eq!(ctx.spent(), 0);
    }

    #[tokio::test]
    async fn only_reviewed_groups_can_skip_the_next_assignment() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 0);
        let (plan, mut delivery) = pair(&ctx);
        review(&ctx, &plan, &mut delivery).await.unwrap();
        assert!(delivery.index.reviewed_groups.is_empty());
        assert!(
            delivery
                .index
                .gaps
                .iter()
                .any(|gap| gap.contains("review incomplete"))
        );

        let mut assignment = Review::collect(&ctx, &plan, &delivery).unwrap();
        assignment.accept(&ctx, &mut delivery, vec!["invalid".into()]);
        assert!(delivery.index.reviewed_groups.is_empty());
        assignment.accept(&ctx, &mut delivery, vec![]);
        assert!(delivery.index.reviewed_groups.contains(&assignment.key));
        let mut legacy = serde_json::to_value(&delivery.index).unwrap();
        let value = legacy.as_object_mut().unwrap();
        value.remove("reviewed_groups");
        value.insert("journey_review".into(), json!("old unsplit selection"));
        let old: crate::Design = serde_json::from_value(legacy).unwrap();
        assert!(old.reviewed_groups.is_empty());
    }

    #[test]
    fn two_single_case_suites_can_supply_a_writer_and_a_reader() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 0);
        let (plan, mut delivery) = pair(&ctx);
        let reader = delivery.cases.get_mut("inspect").unwrap();
        reader.suite_id = "inspection".into();
        reader.revision += 1;
        // A case with unconfirmed links must stay out of the review.
        assert!(
            Review::collect(&ctx, &plan, &delivery)
                .unwrap()
                .cases
                .is_empty()
        );
        let reader = &delivery.cases["inspect"];
        let links = delivery.index.suggested_links(&reader.id).to_vec();
        delivery.index.confirm_links(reader, &plan, links).unwrap();
        let review = Review::collect(&ctx, &plan, &delivery).unwrap();
        assert_eq!(review.cases.len(), 2);
        assert!(review.cases.iter().all(|c| c.method == "example"));
    }

    #[test]
    fn large_reviews_offer_complete_cases_and_name_oversized_omissions() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 3);
        let (plan, delivery) = pair(&ctx);
        let mut review = Review::collect(&ctx, &plan, &delivery).unwrap();
        review.cases = (0..10)
            .map(|i| {
                let mut case = review.cases[i % 2].clone();
                case.id = format!("case-{i}");
                case.setup = "x".repeat(if i == 9 { CASE_BYTES } else { 32_000 });
                case
            })
            .collect();
        let mut gaps = vec![];
        let groups = review.groups(&mut gaps).unwrap();
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].contains("case-9"));
        assert_eq!(groups.len(), 5);
        let mut ids = BTreeSet::new();
        for group in groups {
            assert_eq!(group.cases.len(), 2);
            assert!(serde_json::to_vec(&group.cases).unwrap().len() <= CASE_BYTES);
            for case in group.cases {
                assert_eq!(case.setup.len(), 32_000);
                ids.insert(case.id);
            }
        }
        assert_eq!(ids.len(), 9);
    }

    #[test]
    fn only_an_unchecked_final_cleanup_is_redundant_for_link_review() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 0);
        let (plan, mut delivery) = pair(&ctx);
        let mut review = Review::collect(&ctx, &plan, &delivery).unwrap();
        let plain: Procedure = serde_json::from_str(&proposal()).unwrap();
        let mut longer = plain.clone();
        let mut cleanup = longer.steps[1].clone();
        cleanup.step_id = "clean".into();
        cleanup.before = "verified".into();
        cleanup.after = "removed".into();
        longer.steps.push(cleanup);
        let key = chain(&plain).unwrap();
        assert_ne!(reviewed_actions(&longer, &delivery.cases).unwrap(), key);
        delivery.cases.get_mut("inspect").unwrap().steps[2]
            .checks
            .clear();
        assert_eq!(reviewed_actions(&longer, &delivery.cases).unwrap(), key);
        review.apply(&ctx, &mut delivery, &proposal()).unwrap();
        review
            .apply(
                &ctx,
                &mut delivery,
                &serde_json::to_string(&longer).unwrap(),
            )
            .unwrap();
        assert_eq!(delivery.index.procedures.len(), 1);
        longer.steps.swap(1, 2);
        assert_eq!(
            reviewed_actions(&longer, &delivery.cases).unwrap(),
            chain(&longer).unwrap()
        );
    }

    #[tokio::test]
    async fn link_distinct_assignments_once_without_rewriting_the_cases_on_replay() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 1);
        let (plan, mut delivery) = pair(&ctx);
        let mut review = Review::collect(&ctx, &plan, &delivery).unwrap();
        assert_eq!(review.cases.len(), 2);
        review.accept(&ctx, &mut delivery, vec![proposal(), proposal()]);
        let journey = save(&ctx, &plan, delivery);
        assert!(journey.id.starts_with("journey-link-"));
        let execution = journey.execution_case(&review.cases).unwrap();
        assert_eq!(execution.steps.len(), 2);
        assert!(execution.obligation_ids.is_empty());
        let replay = crate::describe(&ctx).await.unwrap();
        assert_eq!(ctx.spent(), 0);
        assert!(
            replay.files.is_empty() && replay.gaps.is_empty(),
            "{replay:?}"
        );
    }

    #[tokio::test]
    async fn declining_a_link_costs_no_repeat_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 1);
        let (plan, mut delivery) = pair(&ctx);
        let mut assignment = Review::collect(&ctx, &plan, &delivery).unwrap();
        assignment.accept(&ctx, &mut delivery, vec![]);
        review(&ctx, &plan, &mut delivery).await.unwrap();
        assert_eq!(ctx.spent(), 0);
        assert!(delivery.index.gaps.is_empty());
        assert!(
            delivery
                .output
                .files
                .keys()
                .all(|p| !p.starts_with("procedures/"))
        );
    }

    #[tokio::test]
    async fn renew_only_stale_generated_pins_and_preserve_human_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = context(tmp.path(), 0);
        let (plan, mut delivery) = pair(&ctx);
        Review::collect(&ctx, &plan, &delivery).unwrap().accept(
            &ctx,
            &mut delivery,
            vec![proposal()],
        );
        let mut old = save(&ctx, &plan, delivery);
        let mut delivery = Delivery::open(&ctx).unwrap();
        // Refresh one source and leave the other at the saved revision.
        let case = delivery.cases.get_mut("inspect").unwrap();
        case.revision += 1;
        let links = delivery.index.suggested_links(&case.id).to_vec();
        delivery.index.confirm_links(case, &plan, links).unwrap();
        review(&ctx, &plan, &mut delivery).await.unwrap();
        assert_eq!(ctx.spent(), 0);
        assert!(
            delivery
                .index
                .gaps
                .iter()
                .any(|g| g.contains("older case revision"))
        );
        delivery.index.gaps.clear();
        let mut stale = Review::collect(&ctx, &plan, &delivery).unwrap();
        assert_eq!(stale.stale.len(), 1);
        assert!(
            stale
                .apply(&ctx, &mut delivery, &serde_json::to_string(&old).unwrap())
                .is_err()
        );
        let mut fixed = old.clone();
        fixed.steps[1].revision = 3;
        let record = serde_json::to_string(&fixed).unwrap();
        let path = format!("procedures/{}.json", old.id);
        old.title = "Edited by reviewer".into();
        fs::write(ctx.tests.join(&path), serde_json::to_vec(&old).unwrap()).unwrap();
        let mut protected = Review::collect(&ctx, &plan, &delivery).unwrap();
        assert!(protected.stale.is_empty());
        assert!(protected.apply(&ctx, &mut delivery, &record).is_err());
        assert!(delivery.output.files.is_empty());
        old.title = "Check a refused rename".into();
        fs::write(ctx.tests.join(&path), serde_json::to_vec(&old).unwrap()).unwrap();
        stale.apply(&ctx, &mut delivery, &record).unwrap();
        let updated: Procedure = serde_json::from_str(&delivery.output.files[&path]).unwrap();
        assert_eq!(updated.revision, 2);
        assert_eq!(updated.steps[1].revision, 3);
        assert!(stale.stale.is_empty());
    }
}
