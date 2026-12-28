//! Carry the dispatch identity on every live log row, including preparation.

use airstrike_core::execution::Work;
use airstrike_model::{LogEntry, ObservationState};
use airstrike_storage::{Result, Scope};
use airstrike_workers::WorkerLog;
use chrono::Utc;
use tokio::sync::mpsc::Receiver;

fn entry(work: &Work, source: &str, level: &str, message: String) -> LogEntry {
    LogEntry {
        run_id: work.run_id,
        job_id: Some(work.job_id),
        attempt_id: Some(work.attempt_id),
        source: source.into(),
        level: level.into(),
        message,
        step_key: work.step.key.clone(),
        observed_at: Utc::now(),
        ..Default::default()
    }
}

pub(super) async fn status(scope: &Scope, work: &Work, text: impl Into<String>) -> Result<()> {
    scope
        .append_logs(work.run_id, &[entry(work, "executor", "info", text.into())])
        .await
}

/// Publish a completion event for every attempt after the Run commit.
pub(super) async fn recorded(scope: &Scope, states: &[(&Work, ObservationState)]) -> Result<()> {
    let Some((first, _)) = states.first() else {
        return Ok(());
    };
    let entries: Vec<_> = states
        .iter()
        .map(|(work, state)| {
            entry(
                work,
                "executor",
                "info",
                format!("Recorded {state} receipt"),
            )
        })
        .collect();
    scope.append_logs(first.run_id, &entries).await
}

fn stream_entry(work: &Work, frame: WorkerLog) -> Option<LogEntry> {
    // A step cannot impersonate an executor event or choose its log level.
    let level = match frame.stream.as_str() {
        "stdout" | "status" => "info",
        "stderr" => "warn",
        _ => return None,
    };
    Some(entry(work, &frame.stream, level, frame.text))
}

/// Poll alongside the worker, draining the bounded channel in wire order.
/// The caller must always await the worker even when the log sink fails.
pub(super) async fn forward(
    scope: &Scope,
    work: &Work,
    mut receiver: Receiver<WorkerLog>,
) -> Result<()> {
    let mut frames = Vec::with_capacity(32);
    while receiver.recv_many(&mut frames, 32).await != 0 {
        let entries: Vec<_> = frames
            .drain(..)
            .filter_map(|frame| stream_entry(work, frame))
            .collect();
        if !entries.is_empty() {
            scope.append_logs(work.run_id, &entries).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Step;
    use uuid::Uuid;

    #[test]
    fn log_routing_comes_only_from_admitted_work() {
        let work = Work {
            run_id: Uuid::now_v7(),
            job_id: Uuid::now_v7(),
            trial_id: Uuid::now_v7(),
            attempt_id: Uuid::now_v7(),
            assignment_key: "assignment".into(),
            host: "builder".into(),
            binding: "dedicated".into(),
            outputs: Default::default(),
            attachments: Vec::new(),
            step: Step {
                key: "_build".into(),
                ..Default::default()
            },
        };
        let frame = |name: &str| WorkerLog {
            stream: name.into(),
            text: "compiling".into(),
        };
        let row = stream_entry(&work, frame("stderr")).unwrap();
        assert_eq!(row.run_id, work.run_id);
        assert_eq!(row.job_id, Some(work.job_id));
        assert_eq!(row.attempt_id, Some(work.attempt_id));
        assert_eq!(row.step_key, "_build");
        assert_eq!(row.source, "stderr");
        assert_eq!(row.message, "compiling");
        assert!(stream_entry(&work, frame("executor")).is_none());
    }
}
