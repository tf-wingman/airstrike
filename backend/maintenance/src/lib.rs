//! Read-only evidence analysis and proposed updates to a product's test design.
mod diagnose;
pub mod evidence;
pub mod impact;

use airstrike_cases::{Case, Mode, Procedure};
use airstrike_discovery::redact;
use airstrike_harness::{Output, Stage};
use airstrike_planner::{Plan, SCOPE_PATH};
use anyhow::{Result, ensure};
use evidence::Evidence;
use impact::{Design, Review};
use serde_json::json;
use std::collections::BTreeMap;

pub const MAINTENANCE_PATH: &str = "analysis/maintenance.json";
const MAX_BATCH_BYTES: usize = 96 * 1024;
const MAX_BATCH_ITEMS: usize = 12;

fn snapshot(ctx: &Stage, gaps: &mut Vec<String>) -> Result<Design> {
    let mut design = Design::default();
    if ctx
        .list("inventories")?
        .iter()
        .any(|p| p == "inventories/software.json")
    {
        design.inventory = ctx.json("inventories/software.json")?;
    } else {
        gaps.push(
            "The software inventory is missing. Review caller links with the component owner."
                .into(),
        );
    }
    if ctx.list("scope")?.iter().any(|p| p == SCOPE_PATH) {
        let plan: Plan = ctx.json(SCOPE_PATH)?;
        ensure!(plan.schema_version == 1, "Unsupported scope schema");
        for item in plan.obligations {
            ensure!(
                design.obligations.insert(item.id.clone(), item).is_none(),
                "Duplicate obligation in scope"
            );
        }
    } else {
        gaps.push("No plan was available to explain the selection.".into());
    }
    let paths = ctx.list("cases")?;
    let mut cases = Vec::new();
    for path in paths.iter().filter(|path| path.ends_with(".json")) {
        let Ok(case) = ctx.json::<Case>(path) else {
            gaps.push(format!(
                "Cannot load {path}. Restore the case description before review."
            ));
            continue;
        };
        if case.validate(Mode::Draft).is_err()
            || case.id.starts_with("journey.")
            || *path != format!("cases/{}.json", case.id)
        {
            gaps.push(format!(
                "Correct the description or case identity in {path} before review."
            ));
            continue;
        }
        cases.push(case);
    }
    // Derive the same execution identity and numbered checks as the writer.
    // A procedure can only reference pinned source cases, never another journey.
    let families = cases.len();
    for path in ctx
        .list("procedures")?
        .into_iter()
        .filter(|p| p.ends_with(".json"))
    {
        let journey = ctx.json::<Procedure>(&path).and_then(|p| {
            ensure!(
                path == format!("procedures/{}.json", p.id),
                "Procedure ID differs from its file name."
            );
            let reserved = format!("cases/{}.json", p.execution_id());
            ensure!(
                paths.binary_search(&reserved).is_err(),
                "Execution ID conflicts with {reserved}."
            );
            p.execution_case(&cases[..families])
        });
        match journey {
            Ok(case) => cases.push(case),
            Err(error) => gaps.push(redact(&format!("Cannot review {path}. {error:#}"))),
        }
    }
    design.cases = cases.into_iter().map(|c| (c.id.clone(), c)).collect();
    Ok(design)
}

/// Analyze only sanitized evidence. This operation cannot run a test, edit
/// a case, alter an outcome, create an exclusion or grant release acceptance.
pub async fn maintain(ctx: &Stage) -> Result<Output> {
    ensure!(
        ctx.name == "maintain" && !ctx.stopped(),
        "No active maintenance assignment"
    );
    let evidence: Evidence = if ctx.evidence.is_null() {
        Evidence::default()
    } else {
        serde_json::from_value(ctx.evidence.clone())?
    };
    let mut output = Output::default();
    let design = snapshot(ctx, &mut output.gaps)?;
    let mut review = Review {
        schema_version: 1,
        source_revision: ctx.project.source_revision.clone(),
        test_revision: ctx.project.test_revision.clone(),
        ..Default::default()
    };
    if let Some(paths) = &evidence.changed_paths {
        design.changed(paths, &mut review);
    }
    if let Some(run) = &evidence.current {
        if run.test_revision != ctx.project.test_revision && !evidence.review_only_change {
            output.gaps.push(format!(
                "Run {} used another test snapshot. Review changed bindings, fixtures and rules before acting.",
                run.id
            ));
        }
        if run.source_revision != ctx.project.source_revision && evidence.changed_paths.is_none() {
            output.gaps.push("Source revisions differ and no change list is available. Review the owning components.".into());
        }
    }
    if !evidence.has_records() {
        output
            .gaps
            .push("No run observations were supplied. Only change impact can be assessed.".into());
    }
    let mut issues = evidence.issues();
    issues.retain(|issue| {
        if evidence.matches_design(issue, &ctx.project.test_revision) {
            return true;
        }
        output.gaps.push(format!(
            "{}. Historical evidence only. The design changed or could not be verified. Review the original test snapshot.",
            issue.reference()
        ));
        false
    });
    ctx.progress(
        0,
        issues.len(),
        "Reviewing case revisions and prior attempts",
    );
    let mut offset = 0;
    while offset < issues.len() {
        ensure!(!ctx.stopped(), "Maintenance interrupted");
        let start = offset;
        let mut items = Vec::new();
        let mut expected = BTreeMap::new();
        let mut bytes = 0;
        // Send whole items only. An oversized record remains explicitly unresolved.
        while offset < issues.len() && offset - start < MAX_BATCH_ITEMS {
            let issue = &issues[offset];
            if let Some(case) = issue.case(&design) {
                let item = issue.work(offset, &design, case);
                let size = serde_json::to_vec(&item)?.len();
                if size > MAX_BATCH_BYTES {
                    output.gaps.push(format!(
                        "{}. The complete record exceeds one assignment. Inspect the saved evidence.",
                        issue.reference()
                    ));
                } else if bytes + size > MAX_BATCH_BYTES {
                    break;
                } else {
                    bytes += size;
                    items.push(item);
                    expected.insert(offset, issue.omitted());
                }
            }
            offset += 1;
        }
        let mut replies = BTreeMap::new();
        if !items.is_empty() {
            if ctx.remaining() == 0 {
                output.gaps.push(format!(
                    "Items {start} to {} need interpretation. The agent turn budget is exhausted.",
                    offset - 1
                ));
            } else {
                let methods = json!({
                    "purpose": "Propose review only. A native pass cannot establish individual assertions."
                });
                let answer = ctx
                    .ask(
                        &format!("maintenance-{start}"),
                        diagnose::INSTRUCTIONS,
                        &methods,
                        &json!({"items":items}),
                        &diagnose::schema(),
                    )
                    .await;
                match answer.and_then(|v| diagnose::validated(v, &expected)) {
                    Ok(result) => replies = result,
                    Err(error) => output.gaps.push(format!(
                        "Items {start} to {} could not be interpreted. {}",
                        offset - 1,
                        redact(&error.to_string())
                    )),
                }
            }
        }
        ensure!(!ctx.stopped(), "Maintenance interrupted");
        for (index, issue) in issues.iter().enumerate().take(offset).skip(start) {
            output
                .gaps
                .push(issue.record(&design, replies.get(&index), &mut review));
        }
        ctx.progress(offset, issues.len(), "Reviewed maintenance items");
    }

    output.message = format!(
        "{} issue records reviewed. {} proposed actions. No test changes.",
        issues.len(),
        review.proposals.len()
    );
    output.gaps.extend(review.gaps.iter().cloned());
    // Saved output opens the repository at the published revision. Supersede
    // earlier work once so a clean review cannot show stale proposals.
    let has_work = |r: &Review| !r.proposals.is_empty() || !r.gaps.is_empty();
    if has_work(&review)
        || (ctx.list("analysis")?.iter().any(|p| p == MAINTENANCE_PATH)
            && has_work(&ctx.json(MAINTENANCE_PATH)?))
    {
        output.put_json(MAINTENANCE_PATH, &review)?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
