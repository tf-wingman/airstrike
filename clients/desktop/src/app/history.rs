//! Keep the paging cursor independent of older open or directly linked runs.
//! Only a page from the server can advance the contiguous history boundary.
use super::{widgets::*, *};
use std::collections::{HashMap, HashSet, VecDeque};

const PAGE: usize = 50;
const LIMIT: u16 = (PAGE + 1) as u16;

#[derive(Default)]
pub(super) struct History {
    pub rows: Arc<Vec<RunSummary>>,
    head: HashSet<Uuid>,
    before: Option<Uuid>,
    unfinished: HashSet<Uuid>,
    closing: VecDeque<Uuid>,
}

pub(super) struct Snapshot {
    pub cursor: Option<i64>,
    pub detail: TargetDetail,
    pub page: Vec<RunSummary>,
    pub open: Vec<RunSummary>,
}

pub(super) async fn snapshot(api: Client, target: Uuid, baseline: bool) -> Result<Snapshot, Error> {
    // Anchor before reading state. Later changes will still arrive as events.
    let cursor = if baseline {
        Some(api.event_cursor(target).await?)
    } else {
        None
    };
    let (detail, page, open) = tokio::try_join!(
        api.target(target),
        api.runs_page(target, LIMIT, None),
        api.open_runs(target)
    )?;
    Ok(Snapshot {
        cursor,
        detail,
        page,
        open,
    })
}

impl History {
    fn merge(&mut self, target: Uuid, updates: impl IntoIterator<Item = RunSummary>) {
        let rows = Arc::make_mut(&mut self.rows);
        let mut index: HashMap<_, _> = rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let original = rows.len();
        for update in updates {
            if update.target_id != target {
                continue;
            }
            if let Some(&i) = index.get(&update.id) {
                if rows[i].revision < update.revision {
                    rows[i] = update;
                }
            } else {
                index.insert(update.id, rows.len());
                rows.push(update);
            }
        }
        if original != rows.len() {
            rows.sort_unstable_by_key(|r| std::cmp::Reverse((r.created_at, r.id)));
        }
    }

    fn split_page(target: Uuid, page: &mut Vec<RunSummary>) -> Option<Uuid> {
        page.retain(|r| r.target_id == target);
        if page.len() <= PAGE {
            return None;
        }
        page.truncate(PAGE);
        page.last().map(|r| r.id)
    }

    pub fn recent(&mut self, target: Uuid, mut page: Vec<RunSummary>, open: Vec<RunSummary>) {
        let next = Self::split_page(target, &mut page);
        // A burst larger than one page can leave a gap before the old head.
        // Retain those old rows, but let the user page through the new gap.
        if !next.is_some_and(|id| self.head.contains(&id)) {
            self.before = next;
        }
        self.head = page.iter().map(|r| r.id).collect();
        self.unfinished = open
            .iter()
            .filter(|r| r.target_id == target)
            .map(|r| r.id)
            .collect();
        self.merge(target, page.into_iter().chain(open));
        self.check_statuses();
    }

    fn check_statuses(&mut self) {
        self.closing.clear();
        for row in self.rows.iter() {
            if row.status.terminal() {
                self.unfinished.remove(&row.id);
            } else if !self.open(row.id) {
                // It left the open list. Read the final summary separately
                // without delaying the dashboard or inferring a verdict.
                self.closing.push_back(row.id);
            }
        }
    }

    fn older(&mut self, target: Uuid, before: Uuid, mut page: Vec<RunSummary>) {
        if self.before != Some(before) {
            return;
        }
        self.before = Self::split_page(target, &mut page);
        self.merge(target, page);
        self.check_statuses();
    }

    pub fn record(&mut self, target: Uuid, summary: RunSummary) {
        let id = summary.id;
        if summary.target_id != target {
            return;
        }
        self.merge(target, [summary]);
        self.closing.retain(|pending| *pending != id);
        if self.rows.iter().any(|r| r.id == id && !r.status.terminal()) {
            self.unfinished.insert(id);
        } else {
            self.unfinished.remove(&id);
        }
    }

    pub fn open(&self, id: Uuid) -> bool {
        self.unfinished.contains(&id)
    }

    pub fn open_count(&self) -> usize {
        self.unfinished.len()
    }

    pub fn status(&self, row: &RunSummary) -> String {
        if !row.status.terminal() && !self.open(row.id) {
            "Refreshing status…".into()
        } else {
            row.status.to_string()
        }
    }

    pub fn changed(&self, run: &Run) -> bool {
        self.rows
            .iter()
            .any(|r| r.id == run.id && r.revision > run.revision)
    }
}

impl Session {
    pub(super) fn refresh_completed(&mut self, target: Uuid) {
        if self.net.busy(Slot::ClosedRun) {
            return;
        }
        let Some(id) = self.work.history.closing.pop_front() else {
            return;
        };
        self.net.read(
            Slot::ClosedRun,
            move |api| async move { api.run_summary(target, id).await },
            move |app, summary| {
                if app.selected == Some(target) && summary.id == id {
                    app.work.history.record(target, summary);
                    app.refresh_selected_run();
                }
            },
        );
    }

    pub(super) fn refresh_selected_run(&mut self) {
        if self.net.busy(Slot::Run) {
            return;
        }
        if let Some(run) = self.work.execution.run.as_ref()
            && self.work.history.changed(run)
        {
            self.load_run();
        }
    }

    fn older_runs(&mut self) {
        let (Some(target), Some(before)) = (self.selected, self.work.history.before) else {
            return;
        };
        self.net.read(
            Slot::OlderRuns,
            move |api| async move { api.runs_page(target, LIMIT, Some(before)).await },
            move |app, page| {
                if app.selected == Some(target) {
                    app.work.history.older(target, before, page);
                    app.refresh_selected_run();
                }
            },
        );
    }

    pub(super) fn history_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let h = &self.work.history;
            ui.weak(format!("{} loaded", quantity(h.rows.len(), "run")));
            if h.before.is_some() {
                let busy = self.net.busy(Slot::OlderRuns);
                if action(
                    ui,
                    "Load older runs",
                    busy.then_some("Loading the next page."),
                ) {
                    self.older_runs();
                }
                if busy {
                    ui.spinner();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests;
