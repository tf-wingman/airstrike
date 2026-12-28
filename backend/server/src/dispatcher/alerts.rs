//! Escalate unresolved execution problems without interpreting product failures.

use crate::incidents::Incidents;
use airstrike_model::{Incident, IncidentEntry, Job, Run, State};
use airstrike_storage::{Result, Scope};
use chrono::Utc;
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Alerts {
    reported: Option<HashSet<(Uuid, Uuid)>>,
}

impl Alerts {
    /// Recheck on lease acquisition so a crash between a quarantine and its
    /// incident cannot strand the host without an owner verification path.
    pub async fn sync(
        &mut self,
        scope: &Scope,
        run: &Run,
        incidents: Option<&Incidents>,
    ) -> Result<()> {
        for job in run.jobs.iter().filter(|job| needs_attention(job)) {
            if self.reported.is_none() {
                let records = scope.incidents().await?;
                self.reported = Some(
                    records
                        .into_iter()
                        .filter_map(|i| Some((i.run_id, i.job_id?)))
                        .collect(),
                );
            }
            let reported = self.reported.as_mut().expect("loaded incidents");
            let identity = (run.id, job.id);
            if !reported.contains(&identity) {
                let incident = scope.create_incident(&report(run, job)).await?;
                reported.insert(identity);
                // The incident service owns opt-in, eligibility and deduplication.
                // Never await a provider while holding the scheduling lease.
                if let Some(service) = incidents {
                    service.on_exhaustion(scope, &incident, job);
                }
            }
        }
        Ok(())
    }
}

fn needs_attention(job: &Job) -> bool {
    job.quarantined
        || (matches!(job.status, State::Blocked | State::Error)
            && job.trials.iter().any(|trial| !trial.attempts.is_empty()))
}

fn report(run: &Run, job: &Job) -> Incident {
    let now = Utc::now();
    let (title, note) = if job.quarantined {
        (
            "Resource ownership requires verification",
            "The Executor kept the resource quarantined. Verify the original activity has stopped and the environment is safe before release.",
        )
    } else {
        (
            "Execution could not complete",
            "Review the worker receipt and logs before retrying. No further automatic recovery applied.",
        )
    };
    let mut detail = format!(
        "Host {}. Assignment {}. {}",
        job.host, job.assignment_key, job.reason
    );
    if !job.build_host.is_empty() && job.build_host != job.host {
        detail.push_str(&format!(" Build host {}.", job.build_host));
    }
    Incident {
        id: Uuid::now_v7(),
        target_id: run.target_id,
        revision: 1,
        run_id: run.id,
        job_id: Some(job.id),
        title: title.into(),
        detail,
        actions: vec![IncidentEntry {
            actor: "Executor".into(),
            note: note.into(),
            created_at: now,
            ..Default::default()
        }],
        created_at: now,
        updated_at: now,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Attempt, Trial, Verdict};

    #[test]
    fn only_execution_failures_and_quarantines_escalate() {
        let mut run = Run {
            id: Uuid::now_v7(),
            target_id: Uuid::now_v7(),
            ..Default::default()
        };
        run.assessment.verdict = Verdict::Fail;
        let mut job = Job {
            id: Uuid::now_v7(),
            status: State::Blocked,
            host: "test".into(),
            ..Default::default()
        };
        assert!(!needs_attention(&job)); // A planning gap has no operation to reconcile.
        job.trials.push(Trial {
            attempts: vec![Attempt::default()],
            ..Default::default()
        });
        assert!(needs_attention(&job));
        job.status = State::Finished;
        assert!(!needs_attention(&job));
        job.status = State::Aborted;
        job.quarantined = true;
        assert!(needs_attention(&job));
        let incident = report(&run, &job);
        assert_eq!(incident.target_id, run.target_id);
        assert_eq!(incident.run_id, run.id);
        assert_eq!(incident.job_id, Some(job.id));
        assert!(incident.actions[0].note.contains("quarantined"));
    }
}
