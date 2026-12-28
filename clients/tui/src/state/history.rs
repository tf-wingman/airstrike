//! A page cursor is independent of the rows visible to a user. For example,
//! opening an old parent run must never skip the intervening history.

use airstrike_model::RunSummary;
use std::{cmp::Reverse, collections::HashMap};
use uuid::Uuid;

/// Request one additional row to distinguish a full final page from a page
/// that has a continuation. The next request starts just before row 50.
pub const RUN_PAGE_SIZE: u16 = 50;

#[derive(Default)]
pub struct RunHistory {
    pub rows: Vec<RunSummary>,
    pub before: Option<Uuid>,
    newest: Option<Uuid>,
    // More than a page of launches between refreshes can leave a gap.
    // Remember where to resume when paging reconnects to the prior range.
    resume: HashMap<Uuid, Option<Uuid>>,
}

impl RunHistory {
    pub fn active(&self) -> impl Iterator<Item = &RunSummary> {
        self.rows.iter().filter(|r| !r.status.terminal())
    }

    pub fn refresh(&mut self, target: Uuid, recent: Vec<RunSummary>, extra: Vec<RunSummary>) {
        if let Some(prior) = self.newest {
            self.resume.insert(prior, self.before);
        }
        self.newest = recent.first().map(|r| r.id);
        self.page(target, recent, extra);
    }

    pub fn older(&mut self, target: Uuid, before: Uuid, rows: Vec<RunSummary>) {
        if self.before == Some(before) {
            self.page(target, rows, vec![]);
        } else {
            // A burst of new launches changed the next cursor in flight.
            // Retain these rows without consuming the new page boundary.
            self.merge(target, rows);
        }
    }

    fn page(&mut self, target: Uuid, mut rows: Vec<RunSummary>, extra: Vec<RunSummary>) {
        let more = rows.len() > usize::from(RUN_PAGE_SIZE);
        let resume = rows.iter().find_map(|r| self.resume.remove(&r.id));
        rows.truncate(usize::from(RUN_PAGE_SIZE));
        self.before = if more {
            resume.unwrap_or_else(|| rows.last().map(|r| r.id))
        } else {
            self.resume.clear();
            None
        };
        self.merge(target, rows.into_iter().chain(extra));
    }

    /// Keep one summary per run and prefer the highest server revision
    /// regardless of the order of snapshot, history and detail replies.
    pub fn merge(&mut self, target: Uuid, rows: impl IntoIterator<Item = RunSummary>) {
        let mut indexes = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id, i))
            .collect::<HashMap<_, _>>();
        let length = self.rows.len();
        for run in rows.into_iter().filter(|r| r.target_id == target) {
            if let Some(&i) = indexes.get(&run.id) {
                if run.revision > self.rows[i].revision {
                    self.rows[i] = run;
                }
            } else {
                indexes.insert(run.id, self.rows.len());
                self.rows.push(run);
            }
        }
        if length != self.rows.len() {
            self.rows
                .sort_unstable_by_key(|r| Reverse((r.created_at.timestamp_micros(), r.id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::State;

    fn run(n: u128) -> RunSummary {
        RunSummary {
            id: Uuid::from_u128(n),
            revision: 1,
            status: State::Finished,
            ..Default::default()
        }
    }

    fn page(latest: u128) -> Vec<RunSummary> {
        (1..=latest)
            .rev()
            .take(usize::from(RUN_PAGE_SIZE) + 1)
            .map(run)
            .collect()
    }

    #[test]
    fn a_long_history_includes_old_open_work_without_skipping_intermediate_pages() {
        let target = Uuid::nil();
        let mut history = RunHistory::default();
        let active = RunSummary {
            status: State::Running,
            revision: 2,
            ..run(2)
        };
        history.refresh(target, page(251), vec![active.clone()]);
        assert_eq!(history.rows.len(), 51);
        assert_eq!(history.active().count(), 1);
        assert_eq!(history.before, Some(run(202).id));
        history.merge(target, [run(8)]);
        assert_eq!(history.before, Some(run(202).id));
        history.older(target, run(202).id, page(201));
        history.refresh(target, page(253), vec![active]);
        assert_eq!(history.before, Some(run(152).id));
        assert_eq!(history.rows.len(), 104);
        while let Some(before) = history.before {
            history.older(target, before, page(before.as_u128() - 1));
        }
        assert_eq!(history.rows.len(), 253);
        assert_eq!(history.active().next().unwrap().revision, 2);
        history.refresh(
            target,
            page(253),
            vec![RunSummary {
                revision: 3,
                ..run(2)
            }],
        );
        assert!(history.before.is_none());
        assert_eq!(history.active().count(), 0);
        assert_eq!(history.rows[0].id, run(253).id);
        assert_eq!(history.rows[252].id, run(1).id);
    }

    #[test]
    fn paging_bridges_a_launch_burst_and_resumes_at_the_previous_boundary() {
        let target = Uuid::nil();
        let mut history = RunHistory::default();
        history.refresh(target, page(200), vec![]);
        history.older(target, run(151).id, page(150));
        assert_eq!(history.before, Some(run(101).id));
        history.refresh(target, page(272), vec![]);
        assert_eq!(history.before, Some(run(223).id));
        history.older(target, run(223).id, page(222));
        assert_eq!(history.before, Some(run(101).id));
        assert_eq!(history.rows.len(), 172);
        history.older(target, run(101).id, page(100));
        history.older(target, run(51).id, page(50));
        assert_eq!(history.rows.len(), 272);
        assert!(history.before.is_none());
    }
}
