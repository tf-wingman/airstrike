//! Accepted plans and run controls share one commit with their execution records.

use crate::{Command, Error, Result, Scope, Tx};
use airstrike_model::{Access, Job, Run, RunSummary, State, Target};
use serde_json::json;
use sqlx::types::Json;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

impl Scope {
    pub async fn run(&self, run_id: Uuid) -> Result<Run> {
        self.read_run(run_id, false).await
    }

    /// Offline restore verification only. Reading every logical revision
    /// reconstructs intermediate deltas and can be slow for long histories.
    pub async fn verify_run_history(&self, run_id: Uuid) -> Result<i32> {
        let (mut tx, _) = self.read_as(Access::Owner).await?;
        let revision = sqlx::query_scalar(
            "SELECT r.revision
               FROM execution.run r
               JOIN execution.run_revision h ON h.target_id=r.target_id AND h.run_id=r.id
              WHERE r.target_id=$1 AND r.id=$2
              GROUP BY r.id, r.revision
             HAVING count(h.snapshot)=r.revision AND min(h.revision)=1 AND max(h.revision)=r.revision
                AND bool_and(h.snapshot::text = (r.data - 'plan')::text)
                    FILTER (WHERE h.revision=r.revision)",
        )
        .bind(self.target)
        .bind(run_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::Conflict("Missing or inconsistent Run history".into()))?;
        tx.commit().await?;
        Ok(revision)
    }

    /// Poll a Run without loading its frozen plan or per-attempt history.
    pub async fn run_status(&self, run_id: Uuid) -> Result<State> {
        let mut tx = self.read().await?;
        let Json(status) = sqlx::query_scalar(
            "SELECT to_jsonb(status) FROM execution.run WHERE target_id = $1 AND id = $2",
        )
        .bind(self.target)
        .bind(run_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(status)
    }

    /// Scheduler projection. Verified releases affect admission without
    /// rewriting the original record of uncertain work in a historical run.
    pub async fn active_run(&self, run_id: Uuid) -> Result<Run> {
        self.read_run(run_id, true).await
    }

    /// Recheck a committed intent immediately before an external effect.
    /// Abort invalidates admission. Stop allows the current step to finish.
    /// The worker still needs to honor fencing and cancellation after dispatch.
    pub async fn dispatchable(&self, run_id: Uuid, job_id: Uuid, attempt_id: Uuid) -> Result<bool> {
        if self.lease.is_none() {
            return Err(Error::Forbidden);
        }
        let mut tx = self.write().await?;
        let ready: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT FROM execution.attempt a
                 JOIN execution.job j ON j.target_id = a.target_id
                     AND j.run_id = a.run_id AND j.id = a.job_id
                 JOIN execution.run r ON r.target_id = a.target_id AND r.id = a.run_id
                 WHERE a.target_id = $1 AND a.run_id = $2 AND a.job_id = $3 AND a.id = $4
                     AND r.status IN ('running', 'stopping')
                     AND j.status IN ('running', 'stopping')
                     AND a.status IN ('running', 'stopping')
                     AND NOT EXISTS (
                         SELECT FROM execution.pending_quarantine
                         WHERE target_id = $1 AND run_id = $2 AND job_id = $3
                     )
             )",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(job_id)
        .bind(attempt_id)
        .fetch_one(&mut *tx)
        .await?;
        self.finish(tx, None, ready).await
    }

    async fn read_run(&self, run_id: Uuid, active: bool) -> Result<Run> {
        let mut tx = self.read().await?;
        let Json(mut run) =
            sqlx::query_scalar("SELECT data FROM execution.run WHERE target_id = $1 AND id = $2")
                .bind(self.target)
                .bind(run_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(Error::NotFound)?;
        if active {
            mask_releases(&mut tx, &mut run).await?;
        }
        tx.commit().await?;
        Ok(run)
    }

    /// Return oldest work first, including terminal runs that still occupy resources.
    pub async fn work(&self) -> Result<Vec<RunSummary>> {
        Ok(self
            .scheduler_snapshot()
            .await?
            .into_iter()
            .map(|(summary, _)| summary)
            .collect())
    }

    /// Read unresolved job IDs and Run summaries in one snapshot. Verified
    /// releases change these IDs without advancing a historical Run revision.
    pub async fn scheduler_snapshot(&self) -> Result<Vec<(RunSummary, HashSet<Uuid>)>> {
        let mut tx = self.read().await?;
        let rows = sqlx::query_as::<_, (Json<RunSummary>, Vec<Uuid>)>(
            "WITH pending AS (
                 SELECT run_id, array_agg(job_id) AS jobs
                 FROM execution.pending_quarantine WHERE target_id = $1
                 GROUP BY run_id
             )
             SELECT r.summary, coalesce(p.jobs, '{}'::uuid[]) FROM execution.run r
             JOIN (
                 SELECT id FROM execution.run WHERE target_id = $1
                     AND status IN ('queued', 'running', 'stopping', 'stopped', 'aborting')
                 UNION
                 SELECT run_id FROM pending
             ) work ON work.id = r.id
             LEFT JOIN pending p ON p.run_id = r.id
             WHERE r.target_id = $1 ORDER BY r.created_at, r.id",
        )
        .bind(self.target)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|(Json(summary), jobs)| (summary, jobs.into_iter().collect()))
            .collect())
    }

    pub async fn runs(&self) -> Result<Vec<RunSummary>> {
        let mut tx = self.read().await?;
        let rows = sqlx::query_scalar::<_, Json<RunSummary>>(
            "SELECT summary FROM execution.run
             WHERE target_id = $1 ORDER BY created_at DESC, id DESC",
        )
        .bind(self.target)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(summary)| summary).collect())
    }

    /// All nonterminal runs, including those older than a client's history page.
    pub async fn open_runs(&self) -> Result<Vec<RunSummary>> {
        let mut tx = self.read().await?;
        let rows = sqlx::query_scalar::<_, Json<RunSummary>>(
            "SELECT summary FROM execution.run WHERE target_id = $1
             AND status IN ('queued', 'running', 'stopping', 'stopped', 'aborting')
             ORDER BY created_at DESC, id DESC",
        )
        .bind(self.target)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(summary)| summary).collect())
    }

    /// Poll one Run without loading its evidence or the Target's whole history.
    pub async fn run_summary(&self, run: Uuid) -> Result<RunSummary> {
        let mut tx = self.read().await?;
        let Json(summary) = sqlx::query_scalar(
            "SELECT summary FROM execution.run WHERE target_id = $1 AND id = $2",
        )
        .bind(self.target)
        .bind(run)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(summary)
    }

    /// Cursor timestamps come from PostgreSQL to retain its exact precision.
    /// New launches do not shift a previously returned page boundary.
    pub async fn runs_page(&self, limit: u16, before: Option<Uuid>) -> Result<Vec<RunSummary>> {
        if !(1..=200).contains(&limit) {
            return Err(Error::Invalid("Use a Run page size from 1 to 200".into()));
        }
        let mut tx = self.read().await?;
        let cutoff: Option<chrono::DateTime<chrono::Utc>> = match before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT created_at FROM execution.run WHERE target_id = $1 AND id = $2",
                )
                .bind(self.target)
                .bind(id)
                .fetch_one(&mut *tx)
                .await?,
            ),
            None => None,
        };
        let rows = sqlx::query_scalar::<_, Json<RunSummary>>(
            "SELECT summary FROM execution.run
             WHERE target_id = $1 AND (created_at, id) < (coalesce($2::timestamptz, 'infinity'), $3)
             ORDER BY created_at DESC, id DESC LIMIT $4",
        )
        .bind(self.target)
        .bind(cutoff)
        .bind(before.unwrap_or_default())
        .bind(i64::from(limit))
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(summary)| summary).collect())
    }

    pub async fn create_run(
        &self,
        cmd: &Command,
        expected_definition_revision: i32,
        run: &Run,
    ) -> Result<Run> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        if run.plan.revision != expected_definition_revision {
            return Err(Error::Conflict(
                "Plan revision changed. Refresh the preview.".into(),
            ));
        }
        self.insert_run(&mut tx, &target, run, None).await?;
        self.finish(tx, Some(cmd), run.clone()).await
    }

    /// Apply a synchronous state transition to the locked run. The caller checks
    /// the requested control revision inside `edit`. A returned successor starts a
    /// linked rerun and leaves all rows of its predecessor intact.
    pub async fn update_run(
        &self,
        run_id: Uuid,
        cmd: Option<&Command>,
        edit: impl FnOnce(&mut Run) -> Result<Option<Run>> + Send,
    ) -> Result<Run> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if let Some(response) = self.replay(&mut tx, cmd).await? {
            return Ok(response);
        }
        let Json(before): Json<Run> = sqlx::query_scalar(
            "SELECT data FROM execution.run
             WHERE target_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(self.target)
        .bind(run_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let mut run = before.clone();
        let released = if self.lease.is_some() {
            mask_releases(&mut tx, &mut run).await?
        } else {
            HashSet::new()
        };
        if let Some(successor) = edit(&mut run)? {
            if before.plan.revision != target.revision {
                return Err(Error::Conflict(
                    "The original plan is stale. Preview a new launch.".into(),
                ));
            }
            self.insert_run(&mut tx, &target, &successor, Some(run_id))
                .await?;
            return self.finish(tx, cmd, successor).await;
        }
        // The historical record always retains the original quarantine. A
        // scheduler receives the projected state again after the write.
        set_quarantines(&mut run, &released, true);
        if before != run {
            check_change(&before, &mut run)?;
            self.save_change(&mut tx, &run, &before).await?;
        }
        set_quarantines(&mut run, &released, false);
        self.finish(tx, cmd, run).await
    }

    async fn save_change(&self, tx: &mut Tx, run: &Run, before: &Run) -> Result<()> {
        let result = sqlx::query(
            "UPDATE execution.run
             SET revision = $4, status = $5, started_at = $6, finished_at = $7,
                 data = $8, summary = $9
             WHERE target_id = $1 AND id = $2 AND revision = $3",
        )
        .bind(self.target)
        .bind(run.id)
        .bind(before.revision)
        .bind(run.revision)
        .bind(run.status.to_string())
        .bind(run.started_at)
        .bind(run.finished_at)
        .bind(Json(run))
        .bind(Json(RunSummary::from(run)))
        .execute(&mut **tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict(
                "The run changed. Refresh its state.".into(),
            ));
        }
        self.record_run(tx, run, Some(before)).await
    }

    pub(super) async fn insert_run(
        &self,
        tx: &mut Tx,
        target: &Target,
        run: &Run,
        parent: Option<Uuid>,
    ) -> Result<()> {
        let plan = &run.plan;
        if run.target_id != self.target || plan.target_id != self.target {
            return Err(Error::NotFound);
        }
        if run.id.is_nil()
            || run.revision != 1
            || run.parent_run_id != parent
            || Some(run.id) == parent
        {
            return Err(Error::Invalid(
                "Invalid initial run identity or revision.".into(),
            ));
        }
        if !matches_plan(run) {
            return Err(Error::Invalid(
                "Jobs and trials must match the accepted assignments.".into(),
            ));
        }
        if plan.revision != target.revision
            || plan.source != target.source
            || plan.source_revision != target.source_revision
        {
            return Err(Error::Conflict(
                "Target changed. Refresh the preview.".into(),
            ));
        }
        self.ensure_bindings(tx, &plan.definition).await?;

        // A shared digest may reuse an identical plan. Never rebind a digest
        // to different inputs, even when both launches use the same revision.
        let plan_id: Uuid = sqlx::query_scalar(
            "WITH accepted AS (
                 INSERT INTO planning.plan (target_id, revision, digest, data)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (target_id, revision, digest) DO NOTHING
                 RETURNING id
             )
             SELECT id FROM accepted
             UNION ALL
             SELECT id FROM planning.plan
             WHERE target_id = $1 AND revision = $2 AND digest = $3 AND data = $4",
        )
        .bind(self.target)
        .bind(plan.revision)
        .bind(&plan.digest)
        .bind(Json(plan))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| {
            Error::Conflict("Plan digest already identifies different inputs.".into())
        })?;

        sqlx::query(
            "INSERT INTO execution.run
                 (id, target_id, plan_id, parent_run_id, actor_id, revision, status,
                  started_at, finished_at, data, summary)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(run.id)
        .bind(self.target)
        .bind(plan_id)
        .bind(parent)
        .bind(self.actor)
        .bind(run.revision)
        .bind(run.status.to_string())
        .bind(run.started_at)
        .bind(run.finished_at)
        .bind(Json(run))
        .bind(Json(RunSummary::from(run)))
        .execute(&mut **tx)
        .await?;
        self.record_run(tx, run, None).await
    }

    async fn record_run(&self, tx: &mut Tx, run: &Run, before: Option<&Run>) -> Result<()> {
        // check_change guarantees stable job order. Filter before the upsert
        // so a single receipt never locks every other job in the run.
        let changed: Option<Vec<_>> = before.map(|previous| {
            previous
                .jobs
                .iter()
                .zip(&run.jobs)
                .map(|(old, new)| old != new)
                .collect()
        });
        if changed.as_ref().is_none_or(|mask| mask.contains(&true)) {
            self.project_jobs(tx, run.id, changed.as_deref()).await?;
        }
        let kind = if before.is_some() {
            "run.updated"
        } else {
            "run.created"
        };
        self.event(
            tx,
            kind,
            Some(run.id),
            json!({"id": run.id, "revision": run.revision, "status": run.status}),
        )
        .await?;
        Ok(())
    }

    async fn project_jobs(&self, tx: &mut Tx, id: Uuid, changed: Option<&[bool]>) -> Result<()> {
        // Both WITH ORDINALITY and bound PostgreSQL arrays start at one.
        // Each RETURNING projects only changed children to the next level.
        sqlx::query(
            "WITH jobs AS (
                 INSERT INTO execution.job AS j
                     (id, target_id, run_id, plan_id, assignment_key, host_key, status, data)
                 SELECT (value ->> 'id')::uuid, r.target_id, r.id, r.plan_id, value ->> 'assignment_key',
                        nullif(value ->> 'host', ''), value ->> 'status', value
                 FROM execution.run r,
                      jsonb_array_elements(r.data -> 'jobs') WITH ORDINALITY AS work(value, pos)
                 WHERE r.target_id = $1 AND r.id = $2
                     AND ($3::boolean[] IS NULL OR $3[pos::int])
                 ON CONFLICT (target_id, run_id, id) DO UPDATE
                     SET host_key = excluded.host_key, status = excluded.status, data = excluded.data
                     WHERE j.data IS DISTINCT FROM excluded.data
                 RETURNING id, data
             ), trials AS (
                 INSERT INTO execution.trial AS t (id, target_id, run_id, job_id, ordinal, data)
                 SELECT (value ->> 'id')::uuid, $1, $2, j.id, (value ->> 'ordinal')::int, value
                 FROM jobs j, jsonb_array_elements(j.data -> 'trials')
                 ON CONFLICT (target_id, run_id, id) DO UPDATE SET data = excluded.data
                     WHERE t.data IS DISTINCT FROM excluded.data
                 RETURNING id, job_id, data
             )
             INSERT INTO execution.attempt AS a
                 (id, target_id, run_id, job_id, trial_id, ordinal, status, data)
             SELECT (value ->> 'id')::uuid, $1, $2, t.job_id, t.id, (value ->> 'ordinal')::int,
                    value ->> 'status', value
             FROM trials t, jsonb_array_elements(t.data -> 'attempts')
             ON CONFLICT (target_id, run_id, id) DO UPDATE
                 SET status = excluded.status, data = excluded.data
                 WHERE a.data IS DISTINCT FROM excluded.data",
        )
        .bind(self.target)
        .bind(id)
        .bind(changed)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}

async fn mask_releases(tx: &mut Tx, run: &mut Run) -> Result<HashSet<Uuid>> {
    if !run.jobs.iter().any(|job| job.quarantined) {
        return Ok(HashSet::new());
    }
    let released: HashSet<_> = sqlx::query_scalar::<_, Uuid>(
        "SELECT j.id FROM execution.job j
         WHERE j.target_id = $1 AND j.run_id = $2 AND j.quarantined
             AND NOT EXISTS (
                 SELECT FROM execution.pending_quarantine q
                 WHERE q.target_id = j.target_id AND q.run_id = j.run_id AND q.job_id = j.id
             )",
    )
    .bind(run.target_id)
    .bind(run.id)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    set_quarantines(run, &released, false);
    Ok(released)
}

fn set_quarantines(run: &mut Run, released: &HashSet<Uuid>, quarantined: bool) {
    if !released.is_empty() {
        for job in &mut run.jobs {
            if released.contains(&job.id) {
                job.quarantined = quarantined;
            }
        }
    }
}

// Launch fixes the sample count. Retries append attempts to an existing trial.
fn matches_plan(run: &Run) -> bool {
    let mut planned: HashMap<_, _> = run
        .plan
        .assignments
        .iter()
        .map(|a| (a.key.as_str(), a.trials))
        .collect();
    !planned.is_empty()
        && planned.len() == run.plan.assignments.len()
        && run.jobs.len() == planned.len()
        && run.jobs.iter().all(|job| {
            let Some(count) = planned.remove(job.assignment_key.as_str()) else {
                return false;
            };
            count > 0
                && !job.id.is_nil()
                && job.trials.len() == count as usize
                && job
                    .trials
                    .iter()
                    .zip(1..=count)
                    .all(|(trial, ordinal)| !trial.id.is_nil() && trial.ordinal == ordinal)
        })
}

fn check_change(before: &Run, run: &mut Run) -> Result<()> {
    if before.status.terminal() {
        return Err(Error::Conflict(
            "A terminal run requires a linked rerun.".into(),
        ));
    }
    if before.id != run.id
        || before.target_id != run.target_id
        || before.plan != run.plan
        || before.actor != run.actor
        || before.parent_run_id != run.parent_run_id
        || before.created_at != run.created_at
        || before.jobs.len() != run.jobs.len()
        || !before
            .jobs
            .iter()
            .zip(&run.jobs)
            .all(|(old, new)| preserves_history(old, new))
    {
        return Err(Error::Invalid(
            "Cannot replace run inputs or execution history.".into(),
        ));
    }
    let next = before
        .revision
        .checked_add(1)
        .ok_or_else(|| Error::Conflict("Run revision exhausted.".into()))?;
    if run.revision != before.revision && run.revision != next {
        return Err(Error::Conflict("Invalid run revision.".into()));
    }
    run.revision = next;
    Ok(())
}

fn preserves_history(old: &Job, new: &Job) -> bool {
    old.id == new.id
        && old.assignment_key == new.assignment_key
        && (!old.quarantined || new.quarantined)
        && old.trials.len() == new.trials.len()
        && old.trials.iter().zip(&new.trials).all(|(old, new)| {
            old.id == new.id
                && old.ordinal == new.ordinal
                && old.attempts.len() <= new.attempts.len()
                && old.attempts.iter().zip(&new.attempts).all(|(old, new)| {
                    old.id == new.id
                        && old.ordinal == new.ordinal
                        && old.started_at == new.started_at
                        && (!old.status.terminal() || old == new)
                        && new.observations.starts_with(&old.observations)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Attempt, Observation, State, Trial};

    #[test]
    fn each_edit_advances_one_revision_and_keeps_the_plan() {
        let run = Run {
            revision: 1,
            ..Default::default()
        };
        let mut next = run.clone();
        next.status = State::Running;
        check_change(&run, &mut next).unwrap();
        assert_eq!(next.revision, 2);
        check_change(&run, &mut next).unwrap();
        assert_eq!(next.revision, 2);
        next.revision = 3;
        assert!(matches!(
            check_change(&run, &mut next),
            Err(Error::Conflict(_))
        ));
        next.plan.scope.seed = 7;
        assert!(matches!(
            check_change(&run, &mut next),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn an_attempt_can_grow_but_never_lose_an_observation() {
        let job = Job {
            trials: vec![Trial {
                attempts: vec![Attempt {
                    observations: vec![Observation::default()],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut next = job.clone();
        next.trials[0].attempts[0]
            .observations
            .push(Observation::default());
        assert!(preserves_history(&job, &next));
        assert!(!preserves_history(&next, &job));
        next.trials[0].attempts[0].id = Uuid::now_v7();
        assert!(!preserves_history(&job, &next));
    }

    #[test]
    fn only_a_projection_may_clear_a_quarantine() {
        let job = || Job {
            id: Uuid::now_v7(),
            quarantined: true,
            ..Default::default()
        };
        let mut run = Run {
            jobs: vec![job(), job()],
            ..Default::default()
        };
        let history = run.clone();
        let released = HashSet::from([run.jobs[0].id]);
        set_quarantines(&mut run, &released, false);
        assert!(!run.jobs[0].quarantined);
        assert!(run.jobs[1].quarantined);
        assert!(matches!(
            check_change(&history, &mut run),
            Err(Error::Invalid(_))
        ));
        set_quarantines(&mut run, &released, true);
        assert_eq!(run, history);
    }
}
