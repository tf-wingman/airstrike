//! Read-side orchestration for the TUI. Events invalidate resource snapshots.
//! The selected Target is checked again before accepting fresh data.

use crate::{
    draft::Section,
    sheet::Tone,
    state::{Activity, LogFeed, Matrix, Page, Route, Session, Store},
    views::{self, Context, Sheet},
    wire::{Completion, Fetch, Operation, Queue, Reply, Snapshot},
};
use airstrike_model::{Access, LaunchScope};
use airstrike_sdk::display_text;
use crossterm::event::KeyCode;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod chat;
pub use chat::ChatPanel;

#[derive(Debug, PartialEq)]
pub enum Update {
    Ignored,
    Data,
    Accepted,
    Rejected(String),
    Uncertain,
    ContextLost,
    SignedOut,
    Artifact(PathBuf, Vec<u8>),
}

pub struct Workbench {
    pub queue: Queue,
    pub session: Session,
    pub store: Store,
    pub route: Route,
    pub sheet: Sheet,
    pub chat: ChatPanel,
    pub notice: (Tone, String),
    notified_at: Instant,
    history: Vec<Route>,
    requested: Option<Uuid>,
}

impl Workbench {
    pub fn new(requested: Option<Uuid>) -> Self {
        let session = Session::default();
        Self {
            queue: Queue::default(),
            sheet: views::targets(&session),
            session,
            store: Store::default(),
            chat: ChatPanel::default(),
            route: Route::new(Page::Targets),
            history: vec![],
            notice: (Tone::Muted, String::new()),
            notified_at: Instant::now(),
            requested,
        }
    }

    pub fn notify(&mut self, tone: Tone, message: impl Into<String>) {
        self.notice = (tone, display_text(&message.into()));
        self.notified_at = Instant::now();
    }

    pub fn visible_notice(&self) -> Option<(Tone, &str)> {
        (!self.notice.1.is_empty() && self.notified_at.elapsed() < Duration::from_secs(8))
            .then_some((self.notice.0, &self.notice.1))
    }

    pub fn switch(&mut self, target: Option<Uuid>) -> Result<(), &'static str> {
        self.queue.switch(target)?;
        self.chat = ChatPanel::default();
        self.store = Store::default();
        self.session.activity = None;
        self.history.clear();
        self.notice.1.clear();
        self.route = Route::new(if target.is_some() {
            Page::Overview
        } else {
            Page::Targets
        });
        self.refresh();
        self.rebuild();
        Ok(())
    }

    fn revoke(&mut self) {
        self.queue.revoke();
        self.chat = ChatPanel::default();
        self.store = Store::default();
        self.session = Session::default();
        self.history.clear();
        self.route = Route::new(Page::Targets);
        self.rebuild();
    }

    pub fn open(&mut self, page: Page) {
        self.chat.focused = false;
        if self.route.page != page {
            let mut next = Route::new(page);
            if let (Page::Spec(_, a), Page::Spec(_, b)) = (&self.route.page, &next.page)
                && a == b
            {
                // Stable identities keep working and historical selections aligned.
                next.position.matrix_offset = self.route.position.matrix_offset;
                next.position.filter = self.route.position.filter.clone();
                next.position.cursor = self.route.position.cursor.clone();
                next.position.column = self.route.position.column.clone();
            }
            self.history.push(std::mem::replace(&mut self.route, next));
            if self.history.len() > 48 {
                self.history.remove(0);
            }
        }
        self.fetch_page(true);
        self.rebuild();
    }

    pub fn preview(&mut self, scope: LaunchScope) -> Result<(), &'static str> {
        if self.queue.target().is_none() {
            return Err("Select a Target first");
        }
        if self.queue.previewing() || self.queue.busy() {
            return Err("Wait for the current preview or request to finish");
        }
        let detail = self
            .store
            .detail
            .as_ref()
            .ok_or("Wait for the Target to open")?;
        crate::scope::compatible(&scope, &detail.definition)?;
        self.queue.read(Fetch::Plan(scope.clone()));
        if self.store.preview_error.take().as_ref() == Some(&self.notice.1) {
            self.notice.1.clear();
        }
        // Keep the selection editable on rejection. The previous plan can no
        // longer be launched while waiting for a narrower one.
        self.store.requested_scope = Some(scope);
        self.store.preview = None;
        if self.route.page == Page::Plan(None) {
            self.route.position = Default::default();
        }
        self.open(Page::Plan(None));
        Ok(())
    }

    fn reject_preview(&mut self, message: &str) {
        self.notify(Tone::Fail, message);
        // Keep the full planner explanation with its selection even after the
        // footer expires or a later event replaces the last notification.
        self.store.preview_error = Some(self.notice.1.clone());
        self.rebuild();
    }

    pub fn back(&mut self) -> Result<(), &'static str> {
        if let Some(previous) = self.history.pop() {
            self.route = previous;
            self.fetch_page(false);
            self.rebuild();
        } else if self.queue.target().is_some() {
            self.switch(None)?;
        }
        Ok(())
    }

    pub fn rebuild(&mut self) {
        self.sheet = if self.queue.target().is_none() {
            views::targets(&self.session)
        } else if let Some(detail) = self.store.detail.as_deref() {
            let ctx = Context {
                session: &self.session,
                store: &self.store,
                detail,
            };
            match &self.route.page {
                Page::Targets => views::targets(&self.session),
                Page::Overview => ctx.overview(),
                Page::Revisions => ctx.revisions(),
                Page::Revision(rev) => ctx.revision(*rev),
                Page::Members => ctx.members(),
                Page::Events => ctx.events(),
                Page::Collection(section) => ctx.inventory(*section),
                Page::Detail(section, key) => ctx.detail(*section, key),
                Page::Bindings => ctx.bindings(),
                Page::Matrix(source) => ctx.matrix(*source, None),
                Page::Spec(source, key) => ctx.spec(
                    *source,
                    key,
                    self.route.position.column.as_deref(),
                    self.route.position.matrix_offset,
                ),
                Page::SpecCell(source, key, row, column) => {
                    ctx.spec_cell(*source, key, row, column)
                }
                Page::Grid(source) => ctx.grid(*source),
                Page::Configuration(source, key) => ctx.matrix(*source, Some(key)),
                Page::Cell(source, key) => ctx.cell(*source, key),
                Page::Plan(frozen) => ctx.plan(*frozen),
                Page::Runs => ctx.runs(),
                Page::Run(run) => ctx.run(*run),
                Page::Job(run, job) => ctx.job(*run, *job),
                Page::Attempt(run, job, attempt) => ctx.attempt(*run, *job, *attempt),
                Page::Logs(scope) => ctx.logs(*scope),
                Page::Report(run, format) => ctx.report(*run, *format),
                Page::Replay(run) => ctx.replay(*run),
                Page::Calibration(run) => ctx.calibration(*run),
                Page::ReferenceHistory(subject) => ctx.reference_history(subject),
                Page::Models(agent) => ctx.models(agent.as_deref()),
                Page::Incidents => ctx.incidents(),
                Page::Incident(id) => ctx.incident(*id),
            }
        } else {
            Sheet::new(
                "Opening Target",
                "",
                "Checking access and loading the working definition…",
            )
        };
        self.sheet.filter(&self.route.position.filter);
        self.rebuild_chat();
        if let Some(table) = &self.sheet.table
            && self.route.position.column.is_none()
        {
            self.route.position.column = table.column(0).map(str::to_owned);
        }
        let following = self.store.logs.as_ref().is_some_and(|feed| feed.follow);
        if matches!(self.route.page, Page::Logs(_)) && following {
            self.route
                .position
                .cursor
                .navigate(&self.sheet.keys(), 1, KeyCode::End);
        }
    }

    fn read_summary(&mut self) {
        self.queue.read(Fetch::Summary {
            opening: self.store.detail.is_none(),
            active: self.store.history.active().map(|r| r.id).collect(),
        });
    }

    pub fn refresh(&mut self) {
        if self.session.me.is_none() {
            self.queue.read(Fetch::Login);
        } else if self.queue.target().is_none() {
            self.queue.read(Fetch::Targets);
        } else {
            self.read_summary();
            if !self.queue.stale {
                self.fetch_page(true);
            }
        }
    }

    /// The event cursor advances independently of log following and form
    /// input. A periodic refresh checks permissions even on a quiet Target.
    pub fn tick(&mut self, heartbeat: bool) {
        if self.queue.target().is_none()
            && !self.queue.stale
            && let Some(id) = self.focused_target()
            && (heartbeat
                || self
                    .session
                    .activity
                    .as_ref()
                    .is_none_or(|a| a.target != id))
        {
            // Fetch one focused project at most once per tick. Do not query
            // every Target or retain any other project's run records.
            self.queue.read(Fetch::Activity(id));
        }
        if self.queue.stale || self.queue.target().is_none() || self.store.detail.is_none() {
            if heartbeat {
                self.refresh();
            }
            return;
        }
        if heartbeat {
            self.read_summary();
            self.fetch_page(false);
        }
        self.queue.read(Fetch::Events(self.store.event_cursor));
        if let Page::Logs(scope) = &self.route.page
            && let Some(feed) = &self.store.logs
            && feed.follow
        {
            self.queue.read(Fetch::Logs(*scope, feed.after));
        }
    }

    fn focused_target(&self) -> Option<Uuid> {
        let row = self.sheet.selected(&self.route.position.cursor)?;
        let id = Uuid::parse_str(&row.id).ok()?;
        self.session
            .targets
            .iter()
            .any(|t| t.id == id)
            .then_some(id)
    }

    fn fetch_page(&mut self, force: bool) {
        self.fetch_chat();
        let Some(detail) = &self.store.detail else {
            return;
        };
        if let Some(id) = self.route.page.run_id()
            && !matches!(
                self.route.page,
                Page::Logs(_) | Page::Report(..) | Page::ReferenceHistory(_)
            )
            && ((force && !matches!(self.route.page, Page::Calibration(_)))
                || self.store.run(id).is_none_or(|run| {
                    self.store
                        .history
                        .rows
                        .iter()
                        .any(|s| s.id == id && s.revision > run.revision)
                }))
        {
            self.queue.read(Fetch::Run(id));
        }
        match &self.route.page {
            Page::Overview | Page::Incidents | Page::Incident(_) => {
                self.queue.read(Fetch::Incidents)
            }
            Page::Revisions => self.queue.read(Fetch::Revisions),
            Page::Revision(rev) => self.queue.read(Fetch::Revision(*rev)),
            Page::Members if detail.target.access == Access::Owner => {
                self.queue.read(Fetch::Members)
            }
            Page::Bindings => self.queue.read(Fetch::Bindings),
            Page::Events
                if force && self.store.event_cursor > 0 && self.store.events.len() < 500 =>
            {
                self.queue
                    .read(Fetch::RecentEvents((self.store.event_cursor - 500).max(0)));
            }
            Page::Detail(section, key) => {
                for summary in self.store.related(*section, key).into_iter().take(3) {
                    if self
                        .store
                        .run(summary.id)
                        .is_none_or(|run| run.revision < summary.revision)
                    {
                        self.queue.read(Fetch::Run(summary.id));
                    }
                }
            }
            Page::Models(_) | Page::Collection(Section::Agents) if force => {
                self.queue.read(Fetch::Models)
            }
            Page::Grid(Matrix::Working)
            | Page::Matrix(Matrix::Working)
            | Page::Spec(Matrix::Working, _)
            | Page::SpecCell(Matrix::Working, ..)
            | Page::Configuration(Matrix::Working, _)
            | Page::Cell(Matrix::Working, _)
                if force || self.store.working.is_none() =>
            {
                self.queue.read(Fetch::Matrix)
            }
            Page::Report(id, format)
                if force
                    || self
                        .store
                        .report
                        .as_ref()
                        .is_none_or(|(run, mode, _)| run != id || mode != format) =>
            {
                self.queue.read(Fetch::Report(*id, *format))
            }
            Page::Replay(id)
                if force || self.store.replay.as_ref().is_none_or(|(run, _)| run != id) =>
            {
                self.queue.read(Fetch::Replay(*id))
            }
            Page::Calibration(id)
                if force
                    || self
                        .store
                        .calibration
                        .as_ref()
                        .is_none_or(|c| c.run_id != *id) =>
            {
                self.queue.read(Fetch::Calibration(*id))
            }
            Page::ReferenceHistory(subject)
                if force
                    || self
                        .store
                        .reference_history
                        .as_ref()
                        .is_none_or(|(s, _)| s != subject) =>
            {
                self.queue.read(Fetch::ReferenceHistory(subject.clone()))
            }
            Page::Logs(scope) => {
                let reset = self
                    .store
                    .logs
                    .as_ref()
                    .is_none_or(|feed| feed.scope != *scope);
                if reset {
                    self.store.logs = Some(LogFeed::new(*scope));
                }
                if let Some(feed) = &self.store.logs
                    && (reset || force || feed.follow)
                {
                    self.queue.read(Fetch::Logs(*scope, feed.after));
                }
            }
            _ => {}
        }
    }

    pub fn receive(&mut self, done: Completion) -> Update {
        let stale = self.queue.stale;
        if !self.queue.accept(&done) {
            return Update::Ignored;
        }
        let write = matches!(done.request.operation, Operation::Write(_));
        if matches!(&done.request.operation, Operation::Write(w) if matches!(w.change, crate::wire::Change::Reference(..)))
        {
            // A conflict or uncertain receipt can also mean the head changed.
            self.store.calibration = None;
            self.store.reference_history = None;
        }
        let response = match done.result {
            Ok(reply) => reply,
            Err(error) => {
                if error.is_unauthorized() {
                    self.revoke();
                    self.notify(Tone::Fail, "Session expired. Sign in again.");
                    return Update::SignedOut;
                }
                let baseline = matches!(
                    done.request.operation,
                    Operation::Read(Fetch::Summary { .. })
                );
                if baseline && (error.is_forbidden() || error.status() == Some(404)) {
                    self.revoke();
                    self.queue.read(Fetch::Login);
                    self.notify(Tone::Fail, "Target unavailable. Access has been refreshed.");
                    return Update::ContextLost;
                }
                if write && self.queue.uncertain.is_some() {
                    self.notify(
                        Tone::Warn,
                        "Delivery uncertain. Refresh and press R to reconcile this request.",
                    );
                    self.refresh();
                    return Update::Uncertain;
                }
                let message = if error.is_conflict() {
                    format!(
                        "{} · Refresh and review the current revision before resubmitting.",
                        error
                    )
                } else {
                    error.to_string()
                };
                if matches!(done.request.operation, Operation::Read(Fetch::Plan(_))) {
                    self.reject_preview(&message);
                } else {
                    self.notify(Tone::Fail, &message);
                }
                if write || error.is_forbidden() {
                    self.refresh();
                }
                if self.queue.target().is_some() && error.status().is_none() {
                    self.queue.stale = true;
                }
                if write {
                    return Update::Rejected(message);
                }
                return Update::Data;
            }
        };
        if write {
            self.notify(Tone::Good, "Request accepted.");
        }
        match response {
            Reply::Login(me, catalog, targets) => {
                self.session = Session {
                    me: Some(me),
                    catalog,
                    targets,
                    activity: None,
                };
                if let Some(id) = self.requested.take() {
                    if self.session.targets.iter().any(|item| item.id == id) {
                        if let Err(reason) = self.switch(Some(id)) {
                            self.notify(Tone::Fail, reason);
                        }
                    } else {
                        self.notify(Tone::Warn, "Requested Target is unavailable.");
                    }
                }
            }
            Reply::Targets(targets) => {
                if self
                    .session
                    .activity
                    .as_ref()
                    .is_some_and(|a| !targets.iter().any(|t| t.id == a.target))
                {
                    self.session.activity = None;
                }
                self.session.targets = targets;
            }
            Reply::Activity(target, open_runs, latest) => {
                if self.focused_target() != Some(target) {
                    return Update::Ignored;
                }
                self.session.activity = Some(Activity {
                    target,
                    open_runs,
                    latest,
                });
            }
            Reply::Summary(Snapshot {
                detail,
                runs,
                extra,
                cursor,
            }) => {
                if Some(detail.target.id) != self.queue.target() {
                    return Update::Ignored;
                }
                let first = self.store.detail.is_none();
                if first && let Some(cursor) = cursor {
                    self.store.event_cursor = cursor;
                }
                let changed = self.store.detail.as_ref().is_some_and(|d| {
                    d.target.revision != detail.target.revision
                        || d.target.access != detail.target.access
                });
                let access_changed = self
                    .store
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.target.access != detail.target.access);
                self.store.history.refresh(detail.target.id, runs, extra);
                self.store.set_detail(detail);
                if first || stale || changed {
                    self.fetch_page(true);
                } else if matches!(self.route.page, Page::Detail(..))
                    || self.route.page.run_id().is_some()
                {
                    self.fetch_page(false);
                }
                if access_changed {
                    self.chat.drafts.clear();
                    self.notify(
                        Tone::Warn,
                        "Your Target access changed. Open the command again.",
                    );
                    self.rebuild();
                    return Update::ContextLost;
                }
                if stale && self.queue.uncertain.is_none() {
                    self.notify(Tone::Good, "Reconnected and refreshed.");
                }
            }
            Reply::MoreRuns(before, runs) => {
                let Some(target) = self.queue.target() else {
                    return Update::Ignored;
                };
                self.store.history.older(target, before, runs);
                if matches!(self.route.page, Page::Detail(..)) {
                    self.fetch_page(false);
                }
            }
            Reply::FoundRun(summary) => {
                if Some(summary.target_id) != self.queue.target() || self.route.page != Page::Runs {
                    return Update::Ignored;
                }
                let id = summary.id;
                self.store.history.merge(summary.target_id, [*summary]);
                self.open(Page::Run(id));
            }
            Reply::Revisions(revisions) => self.store.revisions = revisions,
            Reply::Revision(version, def) => {
                if self.route.page == Page::Revision(version) {
                    self.store.historical = Some((version, def));
                }
            }
            Reply::Bindings(bindings) => self.store.bindings = bindings,
            Reply::Members(members) => {
                if self
                    .store
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.target.access == Access::Owner)
                {
                    self.store.members = members;
                }
            }
            Reply::Plan(plan) => {
                if Some(plan.target_id) != self.queue.target()
                    || self
                        .store
                        .requested_scope
                        .as_ref()
                        .is_none_or(|scope| !crate::scope::matches(scope, &plan))
                {
                    self.reject_preview("Planner returned a different scope or range. Check the server version and preview again.");
                    return Update::Data;
                }
                self.store.requested_scope = None;
                self.store.preview = Some(plan);
            }
            Reply::Matrix(plan) => {
                if self.store.detail.as_ref().is_some_and(|d| {
                    d.target.id == plan.target_id && d.target.revision == plan.revision
                }) {
                    self.store.working = Some(plan);
                }
            }
            Reply::Run(run) => self.store.put_run(run),
            Reply::Logs(scope, after, page) => {
                if let Some(feed) = &mut self.store.logs
                    && feed.scope == scope
                    && feed.append(after, page)
                    && feed.follow
                    && feed.more
                    && self.route.page == Page::Logs(scope)
                {
                    self.queue.read(Fetch::Logs(scope, feed.after));
                }
            }
            Reply::Report(run, mode, text) => {
                if self.route.page == Page::Report(run, mode) {
                    self.store.report = Some((run, mode, text));
                }
            }
            Reply::Artifact(path, bytes) => return Update::Artifact(path, bytes),
            Reply::Replay(run, result) => {
                if self.route.page == Page::Replay(run) {
                    self.store.replay = Some((run, result));
                }
            }
            Reply::Calibration(report) => {
                if self.route.page == Page::Calibration(report.run_id)
                    && self.queue.target() == Some(report.target_id)
                {
                    self.store.calibration = Some(report);
                }
            }
            Reply::ReferenceHistory(subject, items) => {
                if matches!(&self.route.page, Page::ReferenceHistory(s) if *s == subject)
                    && self.queue.target() == Some(subject.target)
                    && items.iter().all(|item| subject.matches(item))
                {
                    self.store.reference_history = Some((subject, items));
                }
            }
            Reply::Events(page) => {
                let more = page.more;
                if !self.store.append_events(page) {
                    return Update::Ignored;
                }
                if more {
                    self.queue.read(Fetch::Events(self.store.event_cursor));
                } else {
                    self.read_summary();
                    self.fetch_page(false);
                }
            }
            Reply::RecentEvents(page) => self.store.prepend_events(page),
            Reply::Incidents(incidents) => self.store.incidents = incidents,
            Reply::Models(providers) => self.store.providers = providers,
            Reply::Messages(agent, messages) => {
                self.messages(agent, messages);
                return Update::Data;
            }
            Reply::Created(target) => {
                let id = target.id;
                self.session.targets.push(target);
                if let Err(reason) = self.switch(Some(id)) {
                    self.notify(Tone::Fail, reason);
                }
            }
            Reply::Updated(target) => {
                if let Some(detail) = &mut self.store.detail {
                    detail.target = target;
                }
                self.store.working = None;
            }
            Reply::Saved(detail) => {
                if Some(detail.target.id) == self.queue.target() {
                    self.notify(
                        Tone::Good,
                        format!("Saved working revision {}.", detail.target.revision),
                    );
                    self.store.set_detail(detail);
                }
            }
            Reply::Probe(result) => {
                self.notify(
                    if result.available {
                        Tone::Good
                    } else {
                        Tone::Warn
                    },
                    &result.message,
                );
                self.store.probes.insert(result.host.clone(), result);
            }
            Reply::Started(run) => {
                let id = run.id;
                self.store.put_run(run);
                self.open(Page::Run(id));
            }
            Reply::Controlled(original, run) => {
                let id = run.id;
                self.store.put_run(run);
                if original != id {
                    self.open(Page::Run(id));
                }
            }
            Reply::ReferenceRecorded => self.notify(
                Tone::Good,
                "Human reference recorded. Run results are unchanged.",
            ),
            Reply::Incident(incident) => {
                if let Some(prior) = self
                    .store
                    .incidents
                    .iter_mut()
                    .find(|i| i.id == incident.id)
                {
                    *prior = incident;
                }
            }
            Reply::Sent(message) => self.sent(&done.request.operation, message),
            Reply::Interrupted => self.notify(Tone::Good, "Interrupt request accepted."),
        }
        if write {
            self.refresh();
        }
        self.rebuild();
        if write {
            Update::Accepted
        } else {
            Update::Data
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Message, TargetDetail};

    #[test]
    fn notices_yield_to_shortcut_hints_and_remain_readable_until_switching_targets() {
        let mut work = Workbench::new(None);
        work.notify(Tone::Good, "Saved.");
        assert!(work.visible_notice().is_some());
        work.notified_at -= Duration::from_secs(9);
        assert!(work.visible_notice().is_none());
        assert_eq!(work.notice.1, "Saved.");
        work.switch(Some(Uuid::new_v4())).unwrap();
        assert!(work.notice.1.is_empty());
    }

    fn target(work: &mut Workbench, id: Uuid) {
        work.session.me = Some(Default::default());
        work.switch(Some(id)).unwrap();
        let request = work.queue.outgoing.pop_front().unwrap();
        let mut detail = Box::<TargetDetail>::default();
        detail.target.id = id;
        detail.target.name = "Workspace".into();
        let reply = Reply::Summary(Snapshot {
            detail,
            cursor: Some(80_000),
            ..Default::default()
        });
        assert_eq!(
            work.receive(Completion {
                request,
                result: Ok(reply)
            }),
            Update::Data
        );
    }

    #[test]
    fn opening_old_targets_starts_live_at_the_tail_and_reads_recent_events_only_on_demand() {
        use airstrike_model::{Event, EventPage};
        let mut work = Workbench::new(None);
        target(&mut work, Uuid::new_v4());
        assert!(work.store.events.is_empty());
        work.tick(false);
        let live = work.queue.outgoing.pop_back().unwrap();
        assert!(matches!(
            live.operation,
            Operation::Read(Fetch::Events(80_000))
        ));
        work.open(Page::Events);
        let prior = work.queue.outgoing.pop_back().unwrap();
        assert!(matches!(
            prior.operation,
            Operation::Read(Fetch::RecentEvents(79_500))
        ));
        let entries = |values: &[i64]| EventPage {
            entries: values
                .iter()
                .map(|sequence| Event {
                    sequence: *sequence,
                    ..Default::default()
                })
                .collect(),
            next: *values.last().unwrap(),
            more: false,
        };
        work.receive(Completion {
            request: live,
            result: Ok(Reply::Events(entries(&[80_001]))),
        });
        assert!(matches!(
            work.queue.outgoing.back().unwrap().operation,
            Operation::Read(Fetch::Summary { opening: false, .. })
        ));
        work.receive(Completion {
            request: prior,
            result: Ok(Reply::RecentEvents(entries(&[
                79_980, 80_000, 80_001, 80_002,
            ]))),
        });
        assert_eq!(work.store.event_cursor, 80_001);
        assert_eq!(
            work.store
                .events
                .iter()
                .map(|e| e.sequence)
                .collect::<Vec<_>>(),
            [79_980, 80_000, 80_001]
        );
        work.tick(false);
        assert!(matches!(
            work.queue.outgoing.back().unwrap().operation,
            Operation::Read(Fetch::Events(80_001))
        ));
    }

    #[test]
    fn opening_a_target_does_not_contact_chat_and_switching_discards_every_local_context() {
        let mut work = Workbench::new(None);
        target(&mut work, Uuid::new_v4());
        assert!(
            work.queue
                .outgoing
                .iter()
                .all(|request| matches!(request.operation, Operation::Read(Fetch::Incidents)))
        );
        work.show_chat(Some("coordinator".into()));
        let old = work.queue.outgoing.pop_back().unwrap();
        work.route.position.search("private".to_owned());
        target(&mut work, Uuid::new_v4());
        let reply = Reply::Messages("coordinator".into(), vec![Message::default()]);
        assert_eq!(
            work.receive(Completion {
                request: old,
                result: Ok(reply)
            }),
            Update::Ignored
        );
        assert!(work.store.messages.is_empty());
        assert!(!work.chat.visible);
        assert!(work.chat.agent.is_empty());
        assert!(work.route.position.filter.is_empty());
        assert!(work.history.is_empty());
        assert_eq!(work.route.page, Page::Overview);
    }

    #[test]
    fn chat_receipts_must_match_the_sent_target_and_agent() {
        use crate::wire::Change;
        use airstrike_model::SendMessage;
        let mut work = Workbench::new(None);
        let id = Uuid::new_v4();
        target(&mut work, id);
        for (target_id, agent) in [(Uuid::new_v4(), "lead"), (id, "other"), (id, "lead")] {
            work.queue
                .write(Change::Message(SendMessage {
                    agent: "lead".into(),
                    ..Default::default()
                }))
                .unwrap();
            let request = work.queue.outgoing.pop_back().unwrap();
            work.receive(Completion {
                request,
                result: Ok(Reply::Sent(Message {
                    target_id,
                    agent: agent.into(),
                    ..Default::default()
                })),
            });
            assert_eq!(
                !work.store.messages.is_empty(),
                target_id == id && agent == "lead"
            );
        }
        assert_eq!(work.store.messages["lead"].len(), 1);
    }

    #[test]
    fn back_from_frozen_run_preserves_working_matrix_filter() {
        let mut work = Workbench::new(None);
        target(&mut work, Uuid::new_v4());
        work.open(Page::Matrix(Matrix::Working));
        work.route.position.search("linux read".into());
        work.open(Page::Matrix(Matrix::Frozen(Uuid::new_v4())));
        work.back().unwrap();
        assert_eq!(work.route.position.filter, "linux read");
        assert_eq!(work.route.page, Page::Matrix(Matrix::Working));
    }

    #[test]
    fn picker_activity_follows_only_the_focused_authorized_target() {
        let mut work = Workbench::new(None);
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        work.session.me = Some(Default::default());
        work.session.targets = [a, b]
            .into_iter()
            .map(|id| airstrike_model::Target {
                id,
                ..Default::default()
            })
            .collect();
        work.rebuild();
        work.tick(false);
        assert_eq!(work.queue.outgoing.len(), 1);
        let earlier = work.queue.outgoing.pop_front().unwrap();
        assert!(matches!(earlier.operation, Operation::Read(Fetch::Activity(id)) if id==a));
        work.route.position.cursor.select(b.to_string());
        assert_eq!(
            work.receive(Completion {
                request: earlier,
                result: Ok(Reply::Activity(a, 1, None))
            }),
            Update::Ignored
        );
        work.tick(false);
        let request = work.queue.outgoing.pop_front().unwrap();
        work.receive(Completion {
            request,
            result: Ok(Reply::Activity(b, 0, None)),
        });
        assert!(work.sheet.rows[1].detail.contains("No recorded runs"));
        assert!(!work.sheet.rows[0].detail.contains("No recorded runs"));
        work.switch(Some(b)).unwrap();
        assert!(work.session.activity.is_none());
    }
}
