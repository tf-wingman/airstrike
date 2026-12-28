//! Append-only run logs and Target event streams.
//! Cursors are opaque high-water marks, possibly with gaps. Read one row past
//! the page so callers know whether another request is needed.

use crate::{Error, Result, Scope, Tx};
use airstrike_model::{Event, EventPage, LogEntry, LogPage};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

fn page<T>(
    rows: Vec<Json<T>>,
    after: i64,
    limit: i32,
    sequence: impl FnOnce(&T) -> i64,
) -> (Vec<T>, i64, bool) {
    let more = rows.len() > limit as usize;
    let entries: Vec<_> = rows
        .into_iter()
        .take(limit as usize)
        .map(|Json(row)| row)
        .collect();
    let next = entries.last().map(sequence).unwrap_or(after);
    (entries, next, more)
}

fn validate_cursor(after: i64, limit: i32) -> Result<()> {
    if after < 0 || !(1..=1000).contains(&limit) {
        return Err(Error::Invalid(
            "Expected a nonnegative cursor and a page size from 1 to 1000".into(),
        ));
    }
    Ok(())
}

impl Scope {
    pub(super) async fn event(
        &self,
        tx: &mut Tx,
        kind: &str,
        run_id: Option<Uuid>,
        data: Value,
    ) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO audit.event (target_id, actor_id, kind, run_id, data)
             VALUES ($1, $2, $3, $4, $5) RETURNING sequence",
        )
        .bind(self.target)
        .bind(self.actor)
        .bind(kind)
        .bind(run_id)
        .bind(data)
        .fetch_one(&mut **tx)
        .await?)
    }

    /// Take the current cursor before reading a workspace. Changes committed
    /// while the client fetches the initial view remain visible after it.
    pub async fn event_cursor(&self) -> Result<i64> {
        let mut tx = self.read().await?;
        let next = sqlx::query_scalar(
            "SELECT coalesce(max(sequence), 0) FROM audit.event WHERE target_id = $1",
        )
        .bind(self.target)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(next)
    }

    pub async fn events(&self, after: i64, limit: i32) -> Result<EventPage> {
        validate_cursor(after, limit)?;
        let mut tx = self.read().await?;
        let rows = sqlx::query_scalar::<_, Json<Event>>(
            "SELECT to_jsonb(e) FROM (
                SELECT sequence, kind, run_id, data, created_at FROM audit.event
                WHERE target_id = $1 AND sequence > $2 ORDER BY sequence LIMIT $3
             ) e ORDER BY e.sequence",
        )
        .bind(self.target)
        .bind(after)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let (entries, next, more) = page(rows, after, limit, |e| e.sequence);
        Ok(EventPage {
            entries,
            next,
            more,
        })
    }

    /// Append a worker batch in wire order. Ignore caller-supplied sequence
    /// values. Database references also bind jobs and attempts to this run.
    pub async fn append_logs(&self, run_id: Uuid, logs: &[LogEntry]) -> Result<()> {
        let mut tx = self.write().await?;
        if logs.is_empty() {
            tx.commit().await?;
            return Ok(());
        }
        if logs
            .iter()
            .any(|l| l.run_id != run_id || (l.attempt_id.is_some() && l.job_id.is_none()))
        {
            return Err(Error::Invalid(
                "Log batch references the wrong run or lacks a job".into(),
            ));
        }
        let last: i64 = sqlx::query_scalar(
            "WITH appended AS (
                INSERT INTO execution.log_entry
                    (target_id, run_id, job_id, attempt_id, source, level, message, step_key, observed_at)
                SELECT $1, $2, l.job_id, l.attempt_id, l.source, l.level, l.message,
                       nullif(l.step_key, ''), l.observed_at
                  FROM ROWS FROM (jsonb_to_recordset($3::jsonb) AS (
                      job_id uuid, attempt_id uuid, source text, level text,
                      message text, step_key text, observed_at timestamptz
                  )) WITH ORDINALITY AS l
                  ORDER BY l.ordinality
                RETURNING sequence
             ) SELECT max(sequence) FROM appended",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(Json(logs))
        .fetch_one(&mut *tx)
        .await?;
        self.event(
            &mut tx,
            "logs.appended",
            Some(run_id),
            json!({"sequence":last,"count":logs.len()}),
        )
        .await?;
        self.finish(tx, None, ()).await
    }

    pub async fn logs(
        &self,
        run_id: Uuid,
        job_id: Option<Uuid>,
        attempt_id: Option<Uuid>,
        after: i64,
        limit: i32,
    ) -> Result<LogPage> {
        self.log_page(run_id, job_id, attempt_id, after, limit, None)
            .await
    }

    /// Select only dispatcher status records for incident review. Filter
    /// before pagination so worker output never enters the returned sample.
    pub async fn executor_events(
        &self,
        run_id: Uuid,
        job_id: Option<Uuid>,
        attempt_id: Option<Uuid>,
        after: i64,
        limit: i32,
    ) -> Result<LogPage> {
        self.log_page(run_id, job_id, attempt_id, after, limit, Some("executor"))
            .await
    }

    async fn log_page(
        &self,
        run_id: Uuid,
        job_id: Option<Uuid>,
        attempt_id: Option<Uuid>,
        after: i64,
        limit: i32,
        source: Option<&str>,
    ) -> Result<LogPage> {
        validate_cursor(after, limit)?;
        let mut tx = self.read().await?;
        sqlx::query("SELECT 1 FROM execution.run WHERE target_id=$1 AND id=$2")
            .bind(self.target)
            .bind(run_id)
            .fetch_one(&mut *tx)
            .await?;
        let rows = sqlx::query_scalar::<_, Json<LogEntry>>(
            "SELECT to_jsonb(l) FROM (
                SELECT sequence, run_id, job_id, attempt_id, source, level, message,
                       coalesce(step_key, '') AS step_key, observed_at
                FROM execution.log_entry
                WHERE target_id = $1 AND run_id = $2
                  AND ($3::uuid IS NULL OR job_id = $3)
                  AND ($4::uuid IS NULL OR attempt_id = $4)
                  AND ($7::text IS NULL OR source = $7)
                  AND sequence > $5 ORDER BY sequence LIMIT $6
             ) l ORDER BY l.sequence",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(job_id)
        .bind(attempt_id)
        .bind(after)
        .bind(limit + 1)
        .bind(source)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let (entries, next, more) = page(rows, after, limit, |e| e.sequence);
        Ok(LogPage {
            entries,
            next,
            more,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_does_not_skip_unreturned_rows_or_rewind_on_empty_pages() {
        let rows = vec![Json(2), Json(4), Json(9)];
        assert_eq!(page(rows, 1, 2, |e| *e), (vec![2, 4], 4, true));
        assert_eq!(page(vec![Json(9)], 4, 1, |e| *e), (vec![9], 9, false));
        assert_eq!(page::<i64>(vec![], 9, 1, |e| *e), (vec![], 9, false));
        assert!(validate_cursor(-1, 100).is_err());
        assert!(validate_cursor(1, 0).is_err());
        assert!(validate_cursor(1, i32::MAX).is_err());
    }
}
