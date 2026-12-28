//! Select evidence by accepted identity. Deliveries and retries never
//! increase the number of planned trials.
use airstrike_model::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn trials(job: &Job) -> BTreeMap<u32, Result<&Trial, &'static str>> {
    let mut ids = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for trial in &job.trials {
        if !ids.insert(trial.id) {
            duplicates.insert(trial.id);
        }
    }
    let mut trials = BTreeMap::new();
    for trial in &job.trials {
        let entry = if duplicates.contains(&trial.id) || trial.id.is_nil() {
            Err("Invalid or duplicate trial ID")
        } else {
            Ok(trial)
        };
        if trials.insert(trial.ordinal, entry).is_some() {
            trials.insert(trial.ordinal, Err("Conflicting trial ordinals"));
        }
    }
    trials
}

pub(super) fn attempt(trial: &Trial) -> Result<Option<&Attempt>, &'static str> {
    let mut last = None;
    for (index, attempt) in trial.attempts.iter().enumerate() {
        if attempt.ordinal != index as u32 + 1 || attempt.id.is_nil() {
            return Err("Invalid attempt identity or order");
        }
        last = Some(attempt);
        // Follow a retry only after a confirmed pre-response error.
        // A later product response cannot replace prior evidence.
        if !crate::execution::before_response(attempt) {
            break;
        }
    }
    Ok(last)
}

pub(super) fn receipt<'a>(
    attempt: &'a Attempt,
    step: &str,
) -> Result<Option<&'a Observation>, &'static str> {
    let mut receipts = attempt.observations.iter().filter(|o| o.step == step);
    let Some(first) = receipts.next() else {
        return Ok(None);
    };
    if receipts.any(|duplicate| duplicate != first) {
        return Err("Conflicting observations for one step");
    }
    Ok(Some(first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn retries_cannot_erase_an_observed_failure_or_resample_a_response() {
        let observed = |ordinal, state| Attempt {
            id: Uuid::now_v7(),
            ordinal,
            status: if state == ObservationState::Error {
                State::Error
            } else {
                State::Finished
            },
            observations: vec![Observation {
                state,
                step: "save".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut trial = Trial {
            attempts: vec![
                observed(1, ObservationState::Error),
                observed(2, ObservationState::Completed),
                observed(3, ObservationState::Completed),
            ],
            ..Default::default()
        };
        assert_eq!(attempt(&trial).unwrap().unwrap().ordinal, 2);
        trial.attempts[0].observations[0].http_status = Some(502);
        assert_eq!(attempt(&trial).unwrap().unwrap().ordinal, 1);
        trial.attempts[0].observations[0].http_status = None;
        trial.attempts[0].observations[0].state = ObservationState::Uncertain;
        assert_eq!(attempt(&trial).unwrap().unwrap().ordinal, 1);
    }

    #[test]
    fn repeated_delivery_is_distinct_from_conflicting_evidence() {
        let mut attempt = Attempt {
            observations: vec![Observation::default(); 2],
            ..Default::default()
        };
        assert!(receipt(&attempt, "").unwrap().is_some());
        attempt.observations[1].exit_code = Some(1);
        assert!(receipt(&attempt, "").is_err());
    }
}
