//! Implement selected case families in priority order. A worker describes
//! product actions. The backend validates the proposal and owns every write.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::Case;
use airstrike_discovery::{Inventory, redact};
use airstrike_harness::{Output, Stage};
use airstrike_planner::{Plan, SCOPE_PATH};
use anyhow::{Context, Result, ensure};
use futures_util::{StreamExt, stream};
use serde_json::Value;

use crate::{
    Assignment, prompt,
    proposal::{self, Proposal},
    render, reporting,
};

const MAX_BATCH: usize = 6;

/// Paths in the frozen test snapshot. A repeated delivery can reuse identical
/// support files but cannot overwrite an edited implementation.
#[derive(Default)]
struct Drafts {
    paths: BTreeSet<String>,
    out: Output,
    preserved: usize,
    manual: usize,
    written: usize,
}

impl Drafts {
    fn load(&mut self, ctx: &Stage, plan: &Plan) -> Result<Vec<Assignment>> {
        for dir in ["tests", "fixtures", "bindings", "profiles"] {
            self.paths.extend(ctx.list(dir)?);
        }
        let mut prior = crate::prior::Prior::load(ctx, &self.paths, &mut self.out.gaps)?;
        let priorities: BTreeMap<_, _> = plan
            .selected
            .iter()
            .enumerate()
            .map(|(n, id)| (id, n))
            .collect();
        let mut covered = BTreeSet::new();
        let mut ranked = vec![];
        let suites: BTreeSet<_> = ctx.list("suites")?.into_iter().collect();
        for path in ctx
            .list("cases")?
            .into_iter()
            .filter(|p| p.ends_with(".json"))
        {
            let case: Case = match ctx.json::<Case>(&path) {
                Ok(c) if path == format!("cases/{}.json", c.id) => c,
                _ => {
                    self.out
                        .gaps
                        .push(format!("Review the invalid case record at {path}."));
                    continue;
                }
            };
            let Some(rank) = case
                .obligation_ids
                .iter()
                .filter_map(|id| priorities.get(id))
                .min()
            else {
                continue;
            };
            covered.extend(case.obligation_ids.iter().cloned());
            match Assignment::prepare(case, &prior.ready, |p| ctx.json(p)) {
                Ok(mut job) => {
                    let suite_path = format!("suites/{}.json", job.case.suite_id);
                    if suites.contains(&suite_path)
                        && let Err(e) = ctx
                            .json::<airstrike_cases::Suite>(&suite_path)
                            .and_then(|suite| job.include_suite(suite))
                    {
                        self.out
                            .gaps
                            .push(redact(&format!("{path} / {suite_path} needs review. {e}")));
                        continue;
                    }
                    prior.restrict(&mut job);
                    self.preserved += job.preserved;
                    self.manual += job.manual;
                    self.out.gaps.append(&mut job.gaps);
                    if !job.automated.is_empty() {
                        ranked.push((*rank, job));
                    }
                }
                Err(e) => self
                    .out
                    .gaps
                    .push(redact(&format!("{path} needs review. {e}"))),
            }
        }
        for id in &plan.selected {
            if !covered.contains(id) {
                self.out.gaps.push(format!("{id} has no case description."));
            }
        }
        ranked.sort_by_key(|(rank, _)| *rank);
        if ranked.len() > ctx.project.max_cases {
            for (_, job) in ranked.drain(ctx.project.max_cases..) {
                self.out
                    .gaps
                    .push(format!("{} exceeds the case budget.", job.case.id));
            }
        }
        Ok(ranked.into_iter().map(|(_, job)| job).collect())
    }

    fn deliver(&mut self, ctx: &Stage, job: &Assignment, records: &[Value]) -> Result<()> {
        let mut matching = records.iter().filter(|p| p["case_id"] == job.case.id);
        let raw = matching
            .next()
            .context("No implementation record for this family.")?;
        ensure!(
            matching.next().is_none(),
            "Return only one record for the family."
        );
        let proposal: Proposal =
            serde_json::from_value(raw.clone()).context("Invalid proposal fields.")?;
        let targets: Vec<_> = ctx
            .project
            .targets
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["id"].as_str().or_else(|| t.as_str()))
            .collect();
        let result = render::render(job, &proposal, &targets)?;
        if proposal.runner.is_some() {
            crate::prior::check_repairs(job, &result)?;
        }
        for (path, data) in &result.files {
            if self.paths.contains(path) {
                ensure!(
                    ctx.read(path)? == *data,
                    "Preserve the existing asset at {path}."
                );
            }
            ensure!(
                self.out.files.get(path).is_none_or(|s| s == data),
                "Conflicting output at {path}."
            );
        }
        self.out.files.extend(
            result
                .files
                .into_iter()
                .filter(|(path, _)| !self.paths.contains(path)),
        );
        self.out.gaps.extend(result.gaps);
        self.written += proposal.rows.len();
        Ok(())
    }
}

async fn write(
    ctx: &Stage,
    plan: &Plan,
    index: &Inventory,
    batch: &[&Assignment],
    errors: &BTreeMap<String, String>,
) -> Result<Vec<Value>> {
    let label = if errors.is_empty() {
        "implement"
    } else {
        "repair-implementation"
    };
    let item = format!("{label}-{}", batch[0].case.id);
    let work = prompt::work(ctx.source.as_deref(), index, plan, batch, errors);
    let mut reply = ctx
        .ask(
            &item,
            prompt::INSTRUCTIONS,
            &prompt::methods(batch),
            &work,
            &proposal::schema(),
        )
        .await?;
    Ok(serde_json::from_value(reply["implementations"].take())?)
}

/// Supply one fixed assignment per family. Validate each reply independently.
/// The second round only corrects invalid records and uses leftover turns.
pub async fn implement(ctx: &Stage) -> Result<Output> {
    ensure!(!ctx.stopped(), "Implementation stopped.");
    let plan: Plan = ctx.json(SCOPE_PATH)?;
    ensure!(
        plan.schema_version == 1
            && plan.catalog_version == airstrike_methods::VERSION
            && plan.source_revision == ctx.project.source_revision,
        "Refresh scope for this product revision and method catalog."
    );
    let mut state = Drafts::default();
    let tasks = state.load(ctx, &plan)?;
    let total = tasks.len();
    ctx.progress(
        0,
        total,
        "Prepare native test assignments and the report layout.",
    );
    reporting::prepare(ctx, &plan, &mut state.out, total.div_ceil(MAX_BATCH)).await?;
    let stage = ctx.clone();
    let index = if total > 0 && ctx.remaining() > 0 {
        tokio::task::spawn_blocking(move || prompt::index(&stage)).await??
    } else {
        Inventory::default()
    };
    let mut jobs: Vec<_> = tasks.iter().collect();
    let mut corrections = BTreeMap::new();
    let mut completed = 0;
    let mut attempted = false;
    let mut validated = false;
    for round in 0..2 {
        if jobs.is_empty() {
            break;
        }
        let turns = ctx.remaining();
        let size = jobs.len().div_ceil(turns.max(1)).clamp(3, MAX_BATCH);
        let batches: Vec<_> = jobs.chunks(size).take(turns).collect();
        let assigned = batches.iter().map(|b| b.len()).sum::<usize>();
        for job in &jobs[assigned..] {
            let reason = corrections
                .get(&job.case.id)
                .map(String::as_str)
                .unwrap_or("No writer turns remain.");
            state.out.gaps.push(format!("{} / {reason}", job.case.id));
            completed += 1;
        }
        let mut again = BTreeMap::new();
        {
            let mut pending = stream::iter(0..batches.len())
                .map(|i| {
                    let batch = batches[i];
                    let turn = write(ctx, &plan, &index, batch, &corrections);
                    async move { (i, turn.await) }
                })
                .buffered(ctx.project.parallel.max(1));
            while let Some((i, reply)) = pending.next().await {
                ensure!(!ctx.stopped(), "Implementation stopped.");
                let batch = batches[i];
                attempted = true;
                match reply {
                    Ok(records) => {
                        for job in batch {
                            if let Err(err) = state.deliver(ctx, job, &records) {
                                let reason = redact(&err.to_string());
                                if round == 0 {
                                    again.insert(job.case.id.clone(), reason);
                                    continue;
                                }
                                state.out.gaps.push(format!("{} / {reason}", job.case.id));
                            } else {
                                // A precise, justified "no native binding" is a valid decision.
                                validated = true;
                            }
                            completed += 1;
                        }
                        if records
                            .iter()
                            .any(|r| !batch.iter().any(|job| r["case_id"] == job.case.id))
                        {
                            state.out.gaps.push("A writer returned an unassigned case. No changes from that case were applied.".into());
                        }
                    }
                    Err(_) => {
                        for job in batch {
                            state.out.gaps.push(format!(
                                "{} / No complete writer response. See the workflow event.",
                                job.case.id
                            ));
                            completed += 1;
                        }
                    }
                }
                ctx.progress(
                    completed,
                    total,
                    format!("Validated {} new variant bindings.", state.written),
                );
            }
        }
        jobs.retain(|job| again.contains_key(&job.case.id));
        corrections = again;
    }
    ensure!(!ctx.stopped(), "Implementation stopped.");
    ensure!(
        !attempted || validated,
        "No writer returned a valid result. {}",
        state
            .out
            .gaps
            .last()
            .map(String::as_str)
            .unwrap_or("Review the workflow events.")
    );
    state.out.message = format!(
        "{} new variant bindings, {} retained bindings, {} manual checks. No tests started.",
        state.written, state.preserved, state.manual
    );
    ctx.progress(total, total, &state.out.message);
    Ok(state.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assignment::tests::sample, proposal::tests::proposal};
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use airstrike_planner::{Budget, Obligation};
    use airstrike_report::{DEFAULT_TEMPLATE, TEMPLATE_PATH};
    use serde_json::json;
    use std::fs;
    use tokio::sync::mpsc;

    fn snapshot() -> (tempfile::TempDir, Stage, Plan) {
        let root = tempfile::tempdir().unwrap();
        for dir in ["scope", "cases", "templates"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        let ctx = Stage::new(
            "implement",
            Project {
                source_revision: "build".into(),
                targets: json!([{"id":"local"}]),
                max_cases: 8,
                ..Project::default()
            },
            None,
            root.path().into(),
            String::new(),
            Value::Null,
            Client::new(root.path()),
            0,
            mpsc::unbounded_channel().0,
        );
        let plan = Plan {
            schema_version: 1,
            source_revision: "build".into(),
            test_revision: "frozen".into(),
            catalog_version: 1,
            budget: Budget {
                max_cases: 8,
                runner_secs: 60,
                estimated_secs: 5,
                unpriced: 0,
            },
            obligations: vec![Obligation {
                id: "save".into(),
                selected: true,
                ..Default::default()
            }],
            selected: vec!["save".into()],
            required_obligations: vec![],
            gaps: vec![],
        };
        let mut case = sample();
        case.obligation_ids = vec!["save".into()];
        for (name, data) in [("cases/save.json", json!(case)), (SCOPE_PATH, json!(plan))] {
            fs::write(root.path().join(name), data.to_string()).unwrap();
        }
        fs::write(root.path().join(TEMPLATE_PATH), DEFAULT_TEMPLATE).unwrap();
        (root, ctx, plan)
    }

    #[tokio::test]
    async fn exhausted_budget_marks_omissions_without_creating_code_or_replacing_reports() {
        let (_root, ctx, _plan) = snapshot();
        let copy = ctx.clone();
        let out = tokio::spawn(async move { implement(&copy).await })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ctx.spent(), 0);
        assert!(out.files.is_empty());
        assert!(out.gaps.iter().any(|g| g.contains("No writer turns")));
        assert!(out.message.contains("2 manual checks"));
    }

    #[tokio::test]
    async fn a_total_transport_failure_is_retryable() {
        let (root, previous, _) = snapshot();
        let client = Client::new(root.path()).program(root.path().join("missing-app-server"));
        let stage = Stage::new(
            "implement",
            previous.project,
            None,
            root.path().into(),
            String::new(),
            Value::Null,
            client,
            1,
            mpsc::unbounded_channel().0,
        );
        let error = implement(&stage).await.unwrap_err();
        assert_eq!(stage.spent(), 1);
        assert!(error.to_string().contains("No writer"));
    }

    #[tokio::test]
    async fn stale_scope_or_stop_cannot_launch_a_writer() {
        let (_root, mut ctx, _) = snapshot();
        ctx.project.source_revision = "another-build".into();
        assert!(implement(&ctx).await.is_err());
        ctx.project.source_revision = "build".into();
        ctx.stop();
        assert!(implement(&ctx).await.is_err());
        assert_eq!(ctx.spent(), 0);
    }

    #[test]
    fn reject_stale_records_and_preserve_edited_files_atomically() {
        let (root, ctx, plan) = snapshot();
        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        let mut wrong = proposal();
        wrong["revision"] = json!(1);
        assert!(state.deliver(&ctx, &job, &[wrong]).is_err());
        assert!(
            state
                .deliver(&ctx, &job, &[proposal(), proposal()])
                .is_err()
        );
        assert!(state.out.files.is_empty());
        state.deliver(&ctx, &job, &[proposal()]).unwrap();
        let path = state
            .out
            .files
            .keys()
            .find(|p| p.ends_with("rows.json"))
            .unwrap();
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "human edit").unwrap();
        let mut again = Drafts::default();
        again.load(&ctx, &plan).unwrap();
        assert!(again.deliver(&ctx, &job, &[proposal()]).is_err());
        assert!(again.out.files.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "human edit");
    }

    #[test]
    fn rebuild_missing_generated_code_but_never_guess_a_missing_profile() {
        let (root, ctx, plan) = snapshot();
        let mut state = Drafts::default();
        let job = state.load(&ctx, &plan).unwrap().remove(0);
        state.deliver(&ctx, &job, &[proposal()]).unwrap();
        let mut profile = String::new();
        for (path, data) in state.out.files {
            if path.contains("/test_") {
                continue;
            }
            if path.starts_with("profiles/") {
                profile = path.clone();
            }
            let asset = root.path().join(path);
            fs::create_dir_all(asset.parent().unwrap()).unwrap();
            fs::write(asset, data).unwrap();
        }
        let mut restore = Drafts::default();
        let job = restore.load(&ctx, &plan).unwrap().remove(0);
        assert!(job.restore.contains_key("empty"));
        assert_eq!(restore.preserved, 0);
        let mut changed = proposal();
        changed["rows"][0]["targets"] = json!([]);
        assert!(restore.deliver(&ctx, &job, &[changed]).is_err());
        restore.deliver(&ctx, &job, &[proposal()]).unwrap();
        assert_eq!(restore.out.files.len(), 1);
        assert!(restore.out.files.keys().next().unwrap().contains("/test_"));
        fs::remove_file(root.path().join(profile)).unwrap();
        let mut held = Drafts::default();
        let job = held.load(&ctx, &plan).unwrap().remove(0);
        assert_eq!(held.preserved, 0);
        assert!(!job.automated.contains_key("empty"));
        assert!(
            held.out
                .gaps
                .iter()
                .any(|s| s.contains("Review the original binding"))
        );
    }
}
