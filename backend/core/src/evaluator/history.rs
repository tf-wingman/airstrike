//! Select evidence by accepted identity. Deliveries and retries never
//! increase the number of planned trials.
use airstrike_model::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn trials(job: &Job, count: u32) -> BTreeMap<u32, Result<&Trial, &'static str>> {
    let mut ids = BTreeSet::new();
    let mut attempts = BTreeMap::new();
    let mut duplicates = BTreeSet::new();
    let roster = job
        .trials
        .iter()
        .filter(|t| (1..=count).contains(&t.ordinal));
    for trial in roster.clone() {
        if !ids.insert(trial.id) {
            duplicates.insert(trial.id);
        }
        // A copied attempt cannot establish another independent sample.
        if let Ok(Some(accepted)) = attempt(trial)
            && let Some(previous) = attempts.insert(accepted.id, trial.id)
        {
            duplicates.extend([previous, trial.id]);
        }
    }
    let mut trials = BTreeMap::new();
    for trial in roster {
        let entry = if duplicates.contains(&trial.id) || trial.id.is_nil() {
            Err("Invalid or duplicate trial or attempt ID")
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

// Index each attempt once. A single step may support many comparisons.
pub(super) fn receipts(attempt: &Attempt) -> BTreeMap<&str, Result<&Observation, &'static str>> {
    let mut by_step = BTreeMap::new();
    for obs in &attempt.observations {
        by_step
            .entry(obs.step.as_str())
            .and_modify(|first| {
                if *first != Ok(obs) {
                    *first = Err("Conflicting observations for one step");
                }
            })
            .or_insert(Ok(obs));
    }
    by_step
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn an_attempt_belongs_to_only_one_planned_trial() {
        let id = Uuid::now_v7();
        let job = Job {
            trials: [1, 2]
                .map(|ordinal| Trial {
                    ordinal,
                    id: Uuid::now_v7(),
                    attempts: vec![Attempt {
                        id,
                        ordinal: 1,
                        ..Default::default()
                    }],
                })
                .into(),
            ..Default::default()
        };
        assert!(trials(&job, 2).values().all(Result::is_err));
        let only_first_planned = trials(&job, 1);
        assert_eq!(only_first_planned.len(), 1);
        assert!(only_first_planned[&1].is_ok());
    }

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
        assert_eq!(receipts(&attempt).len(), 1);
        assert!(receipts(&attempt)[""].is_ok());
        attempt.observations[1].exit_code = Some(1);
        assert!(receipts(&attempt)[""].is_err());
    }
}
