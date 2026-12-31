//! A final optional turn can see related cases from different assignments.
//! It may propose procedures only. Every source case stays immutable.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, PROCEDURE_SCHEMA, Procedure};
use airstrike_harness::Stage;
use airstrike_planner::Plan;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::delivery::{Delivery, public_record};
use crate::inventory::digest;

const INSTRUCTIONS: &str = include_str!("linking.md");

/// A change of revision, title or handoff wording does not create a second
/// user task. A different variant or step sequence can.
fn chain(p: &Procedure) -> Result<String> {
    digest(
        &p.steps
            .iter()
            .map(|s| (&s.case_id, &s.variant_id, &s.step_id))
            .collect::<Vec<_>>(),
    )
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
        // Use the full selected set in stable order. A successful repair
        // changes which cases have priority, not the review inputs.
        let key = digest(
            &active
                .values()
                .map(|c| (&c.id, c.revision))
                .collect::<Vec<_>>(),
        )?;
        let mut review = Self {
            key,
            ..Self::default()
        };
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
            review.known.insert(chain(&record)?, record.id.clone());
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
                candidates.extend(record.steps.iter().map(|s| (0, "", s.case_id.clone())));
                review.stale.insert(record.id.clone(), record);
            }
        }

        // Suites group user tasks. An explicit workflow may also connect
        // operations in different suites. Do not join isolated unit checks.
        for case in active.values() {
            if active.values().any(|other| {
                case.id != other.id
                    && (case.operation != other.operation
                        || case.implementation != other.implementation)
                    && (case.suite_id == other.suite_id
                        || case.method == "workflow"
                        || other.method == "workflow")
            }) {
                candidates.insert((
                    if case.method == "workflow" { 1 } else { 2 },
                    case.suite_id.as_str(),
                    case.id.clone(),
                ));
            }
        }
        // Offer complete cases, never truncated variants or observations.
        let mut bytes = 96_000usize;
        let mut offered = BTreeSet::new();
        for (_, _, id) in candidates {
            if offered.contains(&id) {
                continue;
            }
            let case = active[&id];
            let size = serde_json::to_vec(case)?.len();
            if size <= bytes {
                bytes -= size;
                review.cases.push(case.clone());
                offered.insert(id);
            }
        }
        Ok(review)
    }

    fn apply(&mut self, ctx: &Stage, delivery: &mut Delivery, raw: &str) -> Result<()> {
        let mut proposal: Procedure = serde_json::from_str(raw)?;
        let signature = chain(&proposal)?;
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
            proposal.id = format!("journey-link-{}", &signature[..16]);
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
        for raw in records.iter().take(4) {
            if let Err(error) = self.apply(ctx, delivery, raw) {
                delivery
                    .index
                    .gaps
                    .push(format!("Procedure link omitted. {error:#}"));
            }
        }
        delivery.index.journey_review.clone_from(&self.key);
    }

    async fn ask(&self, ctx: &Stage) -> Result<Vec<String>> {
        let offered: Vec<_> = self
            .stale
            .values()
            .filter(|p| {
                serde_json::to_vec(*p).is_ok_and(|bytes| bytes.len() <= 12_000)
                    && p.steps
                        .iter()
                        .all(|s| self.cases.iter().any(|c| c.id == s.case_id))
            })
            .take(4)
            .collect();
        let schema = json!({"type":"object","additionalProperties":false,"required":["procedures"],
            "properties":{"procedures":{"type":"array","items":{"type":"string"}}}});
        let result = ctx
            .ask(
                "link-procedures",
                INSTRUCTIONS,
                &json!({"procedure_schema":serde_json::from_str::<Value>(PROCEDURE_SCHEMA)?}),
                &json!({"cases":self.cases,"stale":offered}),
                &schema,
            )
            .await?;
        Ok(serde_json::from_value(result["procedures"].clone())?)
    }
}

pub(crate) async fn review(ctx: &Stage, plan: &Plan, delivery: &mut Delivery) -> Result<()> {
    let mut review = Review::collect(ctx, plan, delivery)?;
    if (review.cases.len() >= 2 || !review.cases.is_empty() && !review.stale.is_empty())
        && ctx.remaining() > 0
        && delivery.index.journey_review != review.key
    {
        match review.ask(ctx).await {
            Ok(records) => review.accept(ctx, delivery, records),
            Err(_) => delivery
                .index
                .gaps
                .push("No complete procedure review. See the workflow event.".into()),
        }
    }
    for id in review.stale.keys() {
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
            mpsc::unbounded_channel().0,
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
