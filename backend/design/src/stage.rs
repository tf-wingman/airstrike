use std::collections::BTreeMap;

use airstrike_cases::Case;
use airstrike_harness::{Output, Stage};
use airstrike_planner::{Plan, SCOPE_PATH};
use anyhow::{Result, ensure};
use futures_util::{StreamExt, stream};

use crate::Assignment;
use crate::delivery::{Correction, Delivery};
use crate::prompt::{self, Evidence, Response};

async fn propose(
    ctx: &Stage,
    evidence: &Evidence,
    cases: &BTreeMap<String, Case>,
    batch: &[Assignment],
    corrections: &BTreeMap<String, Correction>,
) -> Result<Response> {
    let mut input = evidence.work(ctx.source.as_deref(), batch, cases);
    let label = if corrections.is_empty() {
        "describe"
    } else {
        input["correct_these_errors"] = serde_json::to_value(
            batch
                .iter()
                .filter_map(|a| corrections.get(&a.id).map(|e| (&a.id, e)))
                .collect::<BTreeMap<_, _>>(),
        )?;
        "repair-description"
    };
    let reply = ctx
        .ask(
            &format!("{label}-{}", batch[0].id),
            prompt::INSTRUCTIONS,
            &prompt::methods(batch)?,
            &input,
            &prompt::schema(batch),
        )
        .await?;
    Ok(serde_json::from_value(reply)?)
}

/// Propose complete descriptions at a frozen scope. Give each family a first
/// turn before spending the remaining budget on malformed responses.
pub async fn describe(ctx: &Stage) -> Result<Output> {
    let plan: Plan = ctx.json(SCOPE_PATH)?;
    ensure!(
        plan.catalog_version == airstrike_methods::VERSION
            && plan.source_revision == ctx.project.source_revision,
        "Refresh scope for this source and catalog."
    );
    ensure!(!ctx.stopped(), "Description stage stopped.");
    let mut delivery = Delivery::open(ctx)?;
    let pending = delivery.index.pending(
        &plan,
        &delivery.cases,
        &delivery.suites,
        !ctx.instruction.trim().is_empty(),
    )?;
    ensure!(
        pending.len() <= ctx.project.max_cases,
        "Scope exceeds the project case limit."
    );
    let total = pending.len();
    ctx.progress(0, total, "Select evidence for the planned case families.");
    if total != 0 {
        describe_families(ctx, &mut delivery, pending).await?;
    }
    delivery.batch_procedures(ctx).await?;
    crate::linking::review(ctx, &plan, &mut delivery).await?;
    let out = delivery.finish(ctx)?;
    ctx.progress(total, total, &out.message);
    Ok(out)
}

// Choose the budgeted prefix before grouping related cases. The first
// selected case determines suite order. Keep priority within each suite.
fn group_for_turns(jobs: &mut [Assignment], turns: usize) -> usize {
    let size = jobs.len().div_ceil(turns.max(1)).clamp(3, 6);
    let count = jobs.len().min(size.saturating_mul(turns));
    let mut first = BTreeMap::new();
    for (i, job) in jobs[..count].iter().enumerate() {
        first.entry(job.suite_id.clone()).or_insert(i);
    }
    jobs[..count].sort_by_key(|job| first[&job.suite_id]);
    size
}

async fn describe_families(
    ctx: &Stage,
    delivery: &mut Delivery,
    pending: Vec<Assignment>,
) -> Result<()> {
    let total = pending.len();
    let stage = ctx.clone();
    let evidence = tokio::task::spawn_blocking(move || Evidence::load(&stage)).await??;
    let previous = delivery.cases.clone();
    let mut errors: BTreeMap<String, Correction> = BTreeMap::new();
    let priority: BTreeMap<_, _> = pending
        .iter()
        .enumerate()
        .map(|(i, job)| (job.id.clone(), i))
        .collect();
    let mut jobs = pending;
    let mut completed = 0;
    let mut received = false;
    let mut first_error = None;
    for round in 0..2 {
        let turns = ctx.remaining();
        let size = group_for_turns(&mut jobs, turns);
        let batches: Vec<_> = jobs.chunks(size).take(turns).collect();
        let assigned = batches.iter().map(|b| b.len()).sum::<usize>();
        for job in &jobs[assigned..] {
            let reason = errors
                .get(&job.id)
                .map(|e| e.reason.as_str())
                .unwrap_or("Agent turn limit reached.");
            delivery.index.gaps.push(job.gap(reason));
            completed += 1;
        }
        let mut again = BTreeMap::new();
        {
            // Deliver in stable batch order even if independent workers finish out of order.
            let mut workers = stream::iter(0..batches.len())
                .map(|i| {
                    let batch = batches[i];
                    let turn = propose(ctx, &evidence, &previous, batch, &errors);
                    async move { (batch, turn.await) }
                })
                .buffered(ctx.project.parallel.max(1));
            while let Some((batch, response)) = workers.next().await {
                ensure!(!ctx.stopped(), "Description stage stopped.");
                match response {
                    Ok(reply) => {
                        received = true;
                        let invalid = delivery.receive(batch, reply);
                        if round == 0 {
                            completed += batch.len() - invalid.len();
                            for (id, problem) in &invalid {
                                let reason = airstrike_discovery::redact(&problem.reason);
                                ctx.progress(
                                    completed,
                                    total,
                                    format!(
                                        "Correct {id}. {}",
                                        reason.chars().take(200).collect::<String>()
                                    ),
                                );
                            }
                            again.extend(invalid);
                        } else {
                            for job in batch {
                                if let Some(error) = invalid.get(&job.id) {
                                    delivery.index.gaps.push(job.gap(&error.reason));
                                }
                            }
                            completed += batch.len();
                        }
                    }
                    Err(error) => {
                        first_error.get_or_insert(error);
                        for job in batch {
                            delivery.index.gaps.push(job.gap("The designer did not return a complete response. See the workflow error."));
                        }
                        completed += batch.len();
                    }
                }
                ctx.progress(
                    completed,
                    total,
                    "Validate the cases, their checks and procedure references.",
                );
            }
        }
        if again.is_empty() {
            break;
        }
        jobs.retain(|job| again.contains_key(&job.id));
        jobs.sort_by_key(|job| priority[&job.id]);
        errors = again;
    }
    ensure!(!ctx.stopped(), "Description stage stopped.");
    if !received && let Some(error) = first_error {
        return Err(error.context("All case design assignments failed."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_selected_suites_without_promoting_later_cases() {
        let mut jobs: Vec<_> = ["z", "a", "z", "b", "a", "z", "z", "a"]
            .into_iter()
            .enumerate()
            .map(|(i, suite)| Assignment {
                id: i.to_string(),
                suite_id: suite.into(),
                revision: 1,
                obligations: vec![],
            })
            .collect();
        assert_eq!(group_for_turns(&mut jobs, 1), 6);
        let ids: Vec<_> = jobs.iter().map(|job| job.id.as_str()).collect();
        assert_eq!(ids, ["0", "2", "5", "1", "4", "3", "6", "7"]);
    }
}
