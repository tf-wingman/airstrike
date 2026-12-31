use futures_util::{Stream, StreamExt, stream};
use std::{
    collections::BTreeMap,
    task::{Poll, ready},
};

pub const MAX_CASE_BATCH: usize = 6;

/// Only group the highest priority cases that fit the available turns.
/// Preserve first-seen order for suites and for the cases within each suite.
pub fn group_cases<T>(
    jobs: &mut [T],
    turns: usize,
    retry_slots: Option<usize>,
    suite: impl Fn(&T) -> &str,
) -> usize {
    // A repeat timeout should not lose the same neighboring cases again.
    // Split only when the remainder fits in one wave with correction turns left.
    if retry_slots.is_some_and(|slots| jobs.len() <= slots) && jobs.len() <= turns / 2 {
        return 1;
    }
    let size = jobs.len().div_ceil(turns.max(1)).clamp(3, MAX_CASE_BATCH);
    let count = jobs.len().min(size.saturating_mul(turns));
    let mut first = BTreeMap::new();
    for (i, job) in jobs[..count].iter().enumerate() {
        first.entry(suite(job).to_owned()).or_insert(i);
    }
    jobs[..count].sort_by_key(|job| first[suite(job)]);
    size
}

/// Start another independent turn as soon as a worker finishes. A slow first
/// turn delays publication in plan order, but does not occupy the other slots.
pub fn ordered<T: Unpin + Send>(
    parallel: usize,
    turns: impl Iterator<Item = impl Future<Output = T> + Send> + Send,
) -> impl Stream<Item = T> + Unpin + Send {
    let mut workers = stream::iter(turns.enumerate())
        .map(|(index, turn)| async move { (index, turn.await) })
        .buffer_unordered(parallel.max(1));
    let mut finished = BTreeMap::new();
    let mut next = 0;
    stream::poll_fn(move |cx| {
        loop {
            if let Some(output) = finished.remove(&next) {
                next += 1;
                return Poll::Ready(Some(output));
            }
            let Some((index, output)) = ready!(workers.poll_next_unpin(cx)) else {
                return Poll::Ready(None);
            };
            finished.insert(index, output);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        sync::Notify,
        time::{Duration, timeout},
    };

    #[test]
    fn separate_small_retries_when_each_case_has_time_for_a_correction() {
        let batch = |turns, slots| {
            let mut jobs = ["edit", "list", "edit"];
            group_cases(&mut jobs, turns, slots, |name| name)
        };
        assert_eq!(batch(6, Some(3)), 1);
        assert_eq!(batch(6, None), 3);
        assert_eq!(batch(6, Some(2)), 3);
        assert_eq!(batch(5, Some(3)), 3);
    }

    #[tokio::test]
    async fn a_free_worker_starts_the_third_turn_while_the_first_is_pending() {
        let started = &Notify::new();
        let turns = (0..4).map(|i| async move {
            match i {
                0 => started.notified().await,
                2 => started.notify_one(),
                _ => (),
            }
            i
        });
        let output = ordered(2, turns).collect::<Vec<_>>();
        assert_eq!(
            timeout(Duration::from_secs(1), output).await.unwrap(),
            [0, 1, 2, 3]
        );
    }
}
