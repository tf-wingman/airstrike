//! Keep run documents readable by all clients, counting escaped JSON bytes.

use airstrike_model::{Observation, ObservationState, Run};
use airstrike_workers::WorkerFile;
use std::collections::HashMap;
use uuid::Uuid;

pub(super) const MAX_INLINE: usize = 32 * 1024 * 1024;
pub(super) const EXHAUSTED: &str =
    "Run exceeded the inline evidence limit. Use a smaller launch scope";

/// Attempt observations are append-only. Cache just their lengths so a large
/// receipt is measured once per lease even when many jobs share a run.
#[derive(Default)]
pub(super) struct Budget {
    attempts: HashMap<Uuid, (usize, usize)>,
}

/// All receipts in one database transaction share this uncommitted allowance.
pub(super) struct Allowance {
    remaining: usize,
}

impl Budget {
    pub fn allowance(&mut self, run: &Run, limit: usize) -> Allowance {
        let mut total = 0;
        for attempt in run
            .jobs
            .iter()
            .flat_map(|job| &job.trials)
            .flat_map(|trial| &trial.attempts)
        {
            let (count, bytes) = self.attempts.entry(attempt.id).or_default();
            for obs in &attempt.observations[*count..] {
                *bytes += serde_json::to_vec(obs).expect("JSON observation").len();
            }
            *count = attempt.observations.len();
            total += *bytes;
        }
        Allowance {
            remaining: limit.saturating_sub(total),
        }
    }
}

impl Allowance {
    /// Called by the serial receipt writer immediately before registration.
    /// Preserve overflow as an out-of-line attachment and fail closed.
    pub fn spill(&mut self, observation: &mut Observation) -> Option<WorkerFile> {
        let data = serde_json::to_vec(observation).expect("JSON observation");
        if let Some(remaining) = self.remaining.checked_sub(data.len()) {
            self.remaining = remaining;
            return None;
        }
        observation.stdout.clear();
        observation.stderr.clear();
        observation.data = serde_json::Value::Null;
        observation.grades.clear();
        observation.message = EXHAUSTED.into();
        if !matches!(
            observation.state,
            ObservationState::Uncertain | ObservationState::Aborted
        ) {
            observation.state = ObservationState::Error;
        }
        Some(WorkerFile {
            name: format!("{}-observation.json", observation.step),
            media_type: "application/json".into(),
            data,
        })
    }

    /// Count the replacement observation after attaching the overflow file.
    pub fn include_replacement(&mut self, observation: &Observation) {
        let bytes = serde_json::to_vec(observation)
            .expect("JSON observation")
            .len();
        self.remaining = self.remaining.saturating_sub(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Attempt, Job, Trial};

    #[test]
    fn spill_counts_previous_receipts_and_never_releases_an_uncertain_step() {
        let mut run = Run::default();
        let mut job = Job::default();
        let mut trial = Trial::default();
        trial.attempts.push(Attempt::default());
        job.trials.push(trial);
        run.jobs.push(job);
        let mut obs = Observation {
            step: "snapshot".into(),
            stdout: "\n\t\"".repeat(32),
            state: ObservationState::Uncertain,
            ..Default::default()
        };
        let mut budget = Budget::default();
        let size = serde_json::to_vec(&obs).unwrap().len();
        assert!(budget.allowance(&run, size).spill(&mut obs).is_none());
        run.jobs[0].trials[0].attempts[0]
            .observations
            .push(obs.clone());
        assert!(budget.allowance(&run, size * 2).spill(&mut obs).is_none());
        let original = obs.clone();
        let mut batch = budget.allowance(&run, size * 3 - 1);
        assert!(batch.spill(&mut obs).is_none());
        let file = batch.spill(&mut obs).unwrap();
        assert_eq!(
            serde_json::from_slice::<Observation>(&file.data).unwrap(),
            original
        );
        assert_eq!(obs.state, ObservationState::Uncertain);
        assert!(obs.stdout.is_empty());
        batch.include_replacement(&obs);
        let mut completed = Observation::default();
        batch.spill(&mut completed).unwrap();
        assert_eq!(completed.state, ObservationState::Error);
        // A rolled-back batch cannot consume another transaction's allowance.
        assert!(
            budget
                .allowance(&run, size * 2)
                .spill(&mut original.clone())
                .is_none()
        );
    }
}
