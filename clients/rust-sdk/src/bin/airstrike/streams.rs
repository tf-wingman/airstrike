use super::emit;
use airstrike_sdk::{Client, EventQuery, LogQuery};
use anyhow::{Result, ensure};
use clap::{Args, Subcommand};
use serde::Serialize;
use std::time::Duration;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Streams {
    /// Fetch a page of log entries, or follow through the end of a run.
    Logs {
        target: Uuid,
        run: Uuid,
        #[arg(long)]
        job: Option<Uuid>,
        #[arg(long)]
        attempt: Option<Uuid>,
        #[command(flatten)]
        page: Page,
    },
    /// Fetch a page of Target events, or follow until interrupted.
    Events {
        target: Uuid,
        /// Wait for new events, in milliseconds. Defaults to 15000 when following.
        #[arg(long,value_parser=clap::value_parser!(u32).range(0..=25000))]
        wait_ms: Option<u32>,
        #[command(flatten)]
        page: Page,
    },
}

#[derive(Args)]
pub struct Page {
    /// Resume after this cursor for the same filters and Target.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(i64).range(0..))]
    after: i64,
    /// Maximum entries per page.
    #[arg(long,default_value_t=100,value_parser=clap::value_parser!(u32).range(1..=1000))]
    limit: u32,
    /// Stream individual entries as JSON Lines when piped.
    #[arg(long)]
    follow: bool,
}

impl Streams {
    pub async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Logs {
                target,
                run,
                job,
                attempt,
                page,
            } => {
                let mut query = LogQuery {
                    job_id: job,
                    attempt_id: attempt,
                    after: page.after,
                    limit: page.limit,
                };
                let mut final_drain = false;
                loop {
                    let result = client.logs(target, run, &query).await?;
                    if !page.follow {
                        return emit(&result);
                    }
                    query.after = emit_page(
                        query.after,
                        result.next,
                        result.more,
                        &result.entries,
                        |entry| entry.sequence,
                    )?;
                    if result.more {
                        continue;
                    }
                    if final_drain {
                        return Ok(());
                    }
                    // A final worker write can race the first empty page. Drain
                    // the log one more time after observing a terminal state.
                    final_drain = match client.runs(target).await?.iter().find(|r| r.id == run) {
                        Some(summary) => summary.status.terminal(),
                        None => client.run(target, run).await?.status.terminal(),
                    };
                    if !final_drain {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
            Self::Events {
                target,
                wait_ms,
                page,
            } => {
                let mut query = EventQuery {
                    after: page.after,
                    limit: page.limit,
                    wait_ms: wait_ms.unwrap_or(if page.follow { 15_000 } else { 0 }),
                };
                loop {
                    let result = client.events(target, &query).await?;
                    if !page.follow {
                        return emit(&result);
                    }
                    query.after = emit_page(
                        query.after,
                        result.next,
                        result.more,
                        &result.entries,
                        |entry| entry.sequence,
                    )?;
                    if !result.more && result.entries.is_empty() {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                }
            }
        }
    }
}

fn emit_page<T: Serialize>(
    after: i64,
    next: i64,
    more: bool,
    entries: &[T],
    sequence: impl Fn(&T) -> i64,
) -> Result<i64> {
    let mut cursor = after;
    for entry in entries {
        let id = sequence(entry);
        if id <= after || id == cursor {
            continue;
        }
        ensure!(id > cursor, "the server returned out-of-order entries");
        emit(entry)?;
        cursor = id;
    }
    cursor = cursor.max(next);
    ensure!(!more || cursor > after, "the server cursor did not advance");
    Ok(cursor)
}
