//! Resolve procedures against exactly the case revisions selected for this
//! design. Never store a second case description for a procedure.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::{Case, Procedure};
use airstrike_design::Design;
use airstrike_discovery::redact;
use airstrike_harness::Stage;
use airstrike_planner::Plan;
use anyhow::{Result, ensure};

pub fn selected(ctx: &Stage, plan: &Plan, gaps: &mut Vec<String>) -> Result<Vec<Case>> {
    let priorities: BTreeMap<_, _> = plan
        .selected
        .iter()
        .enumerate()
        .map(|(n, id)| (id, n))
        .collect();
    let mut active = BTreeSet::new();
    for obligation in plan.obligations.iter().filter(|o| o.selected) {
        ensure!(
            obligation.decision == "include"
                && priorities.contains_key(&obligation.id)
                && active.insert(&obligation.id),
            "Scope decisions do not match the selected obligations."
        );
    }
    ensure!(
        active.len() == plan.selected.len(),
        "Scope selections are missing or duplicated."
    );
    let design = Design::load(ctx)?;
    let mut covered = BTreeSet::new();
    let mut ranked = vec![];
    for path in ctx
        .list("cases")?
        .into_iter()
        .filter(|p| p.ends_with(".json"))
    {
        let case = match ctx.json::<Case>(&path) {
            Ok(c) if path == format!("cases/{}.json", c.id) && !c.id.starts_with("journey.") => c,
            _ => {
                gaps.push(format!("Review the invalid case record at {path}."));
                continue;
            }
        };
        if let Some(rank) = case
            .obligation_ids
            .iter()
            .filter_map(|id| priorities.get(id))
            .min()
        {
            covered.extend(case.obligation_ids.iter().cloned());
            // A shared case can outlive a narrower scope. Do not give the
            // writer an excluded variant or silently edit a reviewed family.
            if let Some(excluded) = case.obligation_ids.iter().find(|id| !active.contains(id)) {
                gaps.push(format!(
                    "{path} includes {excluded} outside the current scope. Review the family before implementation."
                ));
                continue;
            }
            if let Err(error) = design.verify_draft_inputs(&case, plan) {
                gaps.push(format!(
                    "{path} needs review before implementation. {error}"
                ));
                continue;
            }
            ranked.push((*rank, case));
        }
    }
    for id in &plan.selected {
        if !covered.contains(id) {
            gaps.push(format!("{id} has no case description."));
        }
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    if ranked.len() > ctx.project.max_cases {
        for (_, case) in ranked.drain(ctx.project.max_cases..) {
            gaps.push(format!("{} exceeds the case budget.", case.id));
        }
    }

    // A procedure reuses existing families. It consumes writer turns but
    // adds no case to the plan and earns no coverage for its sources.
    let mut cases: Vec<_> = ranked.into_iter().map(|(_, case)| case).collect();
    let families = cases.len();
    for path in ctx
        .list("procedures")?
        .into_iter()
        .filter(|p| p.ends_with(".json"))
    {
        let journey = ctx.json::<Procedure>(&path).and_then(|p| {
            ensure!(
                path == format!("procedures/{}.json", p.id),
                "procedure ID does not match the file"
            );
            p.execution_case(&cases[..families])
        });
        match journey {
            Ok(case) => cases.push(case),
            Err(e) => gaps.push(redact(&format!(
                "{path} cannot use the selected cases. {e:#}"
            ))),
        }
    }
    Ok(cases)
}
