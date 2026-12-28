use super::{cells, checks, decide};
use airstrike_model::*;
use std::collections::BTreeSet;

const ORIGINAL: &str = "airstrike-evaluator/v1";
pub const VERSION: &str = "airstrike-evaluator/v2";

// Bind full observations, including text beyond a display excerpt. Select
// only accepted attempts. A duplicate delivery or an extra trial cannot
// change this receipt set. Hash one observation at a time to bound memory.
fn receipts(run: &Run, checks: &[CheckResult]) -> BTreeSet<String> {
    let selected: BTreeSet<_> = checks
        .iter()
        .filter_map(|c| Some((c.assignment_key.as_str(), c.trial_id, c.attempt_id?)))
        .collect();
    let mut receipts = BTreeSet::new();
    for job in &run.jobs {
        for trial in &job.trials {
            for attempt in &trial.attempts {
                let identity = (job.assignment_key.as_str(), trial.id, attempt.id);
                if selected.contains(&identity) {
                    receipts.extend(
                        attempt
                            .observations
                            .iter()
                            .map(|obs| digest(&(identity, obs))),
                    );
                }
            }
        }
    }
    receipts
}

fn coverage(plan: &Plan, counts: &Counts) -> CoverageStats {
    let mut stats = CoverageStats {
        truncated: plan.truncated,
        evaluated: counts.pass + counts.fail,
        ..Default::default()
    };
    for obligation in &plan.obligations {
        match obligation.disposition {
            Disposition::Selected => stats.selected += 1,
            Disposition::Excluded => stats.excluded += 1,
            Disposition::Unselected => stats.unselected += 1,
            Disposition::NotApplicable => stats.not_applicable += 1,
            Disposition::Invalid => stats.invalid += 1,
            Disposition::Unspecified => stats.gaps += 1,
            Disposition::Missing => stats.missing += 1,
        }
    }
    stats.applicable = stats.selected + stats.excluded + stats.unselected + stats.missing;
    stats
}

/// Evaluate the accepted manifest and recorded receipts. Neither a prior
/// assessment nor a worker, clock, current definition or agent is consulted.
pub fn assess(run: &Run) -> Assessment {
    evaluate(run, VERSION)
}

fn evaluate(run: &Run, version: &str) -> Assessment {
    let (checks, cells) = match checks(run) {
        Ok(checks) => {
            let cells = cells(&run.plan, &checks);
            (checks, cells)
        }
        Err(reason) => {
            let cells = run
                .plan
                .obligations
                .iter()
                .filter(|o| o.disposition == Disposition::Selected)
                .map(|o| cells::unavailable(o, &reason))
                .collect();
            (Vec::new(), cells)
        }
    };
    let (verdict, counts) = decide(cells.iter().map(|cell| cell.verdict), 0);
    let mut assessment = Assessment {
        evaluator: version.to_owned(),
        digest: String::new(),
        coverage: coverage(&run.plan, &counts),
        cells,
        checks,
        counts,
        verdict,
    };
    super::excerpts::fit(&mut assessment);
    assessment.digest = if version == ORIGINAL {
        digest(&(&run.plan.digest, &assessment))
    } else {
        digest(&(
            &run.plan.digest,
            &assessment,
            receipts(run, &assessment.checks),
        ))
    };
    assessment
}

/// Verify a saved assessment offline. A later evaluator release must
/// supply the accepted version explicitly before handling historical runs.
pub fn replay(run: &Run) -> Result<Assessment, String> {
    if run.target_id != run.plan.target_id
        || crate::planner::plan_digest(&run.plan) != run.plan.digest
    {
        return Err("Frozen plan failed its integrity check".into());
    }
    let version = run.assessment.evaluator.as_str();
    if !matches!(version, ORIGINAL | VERSION) {
        return Err("The evaluator version for this run is unavailable".into());
    }
    if crate::planner::pinned_evaluator(&run.plan.compiler).is_some_and(|pin| pin != version) {
        return Err("The recorded evaluator differs from the frozen plan".into());
    }
    let result = evaluate(run, version);
    if result != run.assessment {
        return Err("Recorded decisions differ from the replay".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_a_legacy_digest_on_a_plan_that_requires_full_receipts() {
        let mut run = Run::default();
        run.plan.compiler = crate::planner::compiler();
        run.plan.digest = crate::planner::plan_digest(&run.plan);
        run.assessment = evaluate(&run, ORIGINAL);
        assert!(replay(&run).unwrap_err().contains("frozen plan"));
    }

    #[test]
    fn verify_the_plan_revision_and_saved_decision_before_returning_a_replay() {
        let mut run = Run::default();
        run.plan.digest = crate::planner::plan_digest(&run.plan);
        run.assessment = evaluate(&run, ORIGINAL);
        assert_eq!(replay(&run).unwrap(), run.assessment);
        run.assessment = assess(&run);
        assert_eq!(replay(&run).unwrap(), run.assessment);
        run.assessment.evaluator = "unavailable".into();
        assert!(replay(&run).unwrap_err().contains("version"));
        run.assessment.evaluator = VERSION.into();
        run.assessment.verdict = Verdict::Pass;
        assert!(replay(&run).unwrap_err().contains("decisions"));
        run.plan.revision += 1;
        assert!(replay(&run).unwrap_err().contains("integrity"));
    }

    #[test]
    fn planning_dispositions_never_turn_into_product_passes() {
        let mut run = Run::default();
        run.plan.truncated = true;
        run.plan.obligations = Disposition::ALL
            .iter()
            .map(|d| Obligation {
                disposition: *d,
                ..Default::default()
            })
            .collect();
        run.assessment.verdict = Verdict::Pass;
        let result = assess(&run);
        assert_eq!(result.verdict, Verdict::Error);
        assert_eq!(result.counts.error, 1);
        assert_eq!(
            result.coverage,
            CoverageStats {
                applicable: 4,
                selected: 1,
                evaluated: 0,
                excluded: 1,
                unselected: 1,
                invalid: 1,
                not_applicable: 1,
                gaps: 1,
                missing: 1,
                truncated: true
            }
        );
        run.assessment = result.clone();
        assert_eq!(assess(&run), result);
        run.plan.obligations.clear();
        let empty = assess(&run);
        assert_eq!(empty.verdict, Verdict::NotRun);
        assert_eq!(empty.counts, Counts::default());
        assert_ne!(empty.digest, result.digest);
    }
}
