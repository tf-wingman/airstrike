use super::{cells, checks, decide};
use airstrike_model::*;

pub const VERSION: &str = "airstrike-evaluator/v1";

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
        evaluator: VERSION.to_owned(),
        digest: String::new(),
        coverage: coverage(&run.plan, &counts),
        cells,
        checks,
        counts,
        verdict,
    };
    super::excerpts::fit(&mut assessment);
    assessment.digest = digest(&(&run.plan.digest, &assessment));
    assessment
}

#[cfg(test)]
mod tests {
    use super::*;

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
