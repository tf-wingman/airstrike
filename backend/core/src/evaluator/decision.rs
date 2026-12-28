use airstrike_model::{Counts, Verdict};

/// Count a complete set of planned inputs at one level of aggregation.
/// Zero selects unanimity. Unknown inputs supply an upper bound, never
/// a confirmed success. An empty scope cannot establish a product verdict.
pub fn decide(inputs: impl IntoIterator<Item = Verdict>, minimum: u32) -> (Verdict, Counts) {
    let mut counts = Counts::default();
    let mut total = 0u32;
    for verdict in inputs {
        total += 1;
        match verdict {
            Verdict::Pass => counts.pass += 1,
            Verdict::Fail => counts.fail += 1,
            Verdict::Running => counts.running += 1,
            Verdict::Error => counts.error += 1,
            Verdict::Blocked => counts.blocked += 1,
            Verdict::Inconclusive => counts.inconclusive += 1,
            Verdict::NotRun => counts.not_run += 1,
        }
    }
    let required = if minimum == 0 { total } else { minimum };
    let verdict = if required > total {
        Verdict::Error
    } else if total == 0 {
        Verdict::NotRun
    } else if counts.pass >= required {
        Verdict::Pass
    } else if total - counts.fail < required {
        Verdict::Fail
    } else if counts.running > 0 {
        Verdict::Running
    } else if counts.error > 0 {
        Verdict::Error
    } else if counts.blocked > 0 {
        Verdict::Blocked
    } else if counts.not_run == total {
        Verdict::NotRun
    } else {
        Verdict::Inconclusive
    };
    (verdict, counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    #[test]
    fn distinguish_an_incomplete_threshold_from_an_established_failure() {
        let mut prompts = vec![Pass; 17];
        prompts.extend([Fail, Fail, Inconclusive]);
        assert_eq!(decide(prompts.clone(), 18).0, Inconclusive);
        prompts[19] = Fail;
        assert_eq!(decide(prompts.clone(), 18).0, Fail);
        prompts[19] = Pass;
        assert_eq!(decide(prompts, 18).0, Pass);
        assert_eq!(decide([Pass, Pass, Error], 2).0, Pass);
        assert_eq!(decide([Pass, Pass, Error], 0).0, Error);
    }

    #[test]
    fn an_established_failure_retains_other_activity_and_observer_errors() {
        let (verdict, counts) = decide([Fail, Error, Running], 0);
        assert_eq!(verdict, Fail);
        assert_eq!((counts.fail, counts.error, counts.running), (1, 1, 1));
        assert_eq!(decide([NotRun, NotRun], 0).0, NotRun);
        assert_eq!(decide([NotRun, Pass], 0).0, Inconclusive);
        assert_eq!(decide([Blocked, Pass], 0).0, Blocked);
        assert_eq!(decide([], 0).0, NotRun);
    }
}
