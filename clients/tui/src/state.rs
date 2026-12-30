//! Target-local snapshots and navigation. No credentials, evidence or drafts
//! are persisted. A route carries stable IDs, never a position in a live list.

use crate::{
    draft::Section, navigation::Workspace, review::Subject, sheet::Position, wire::LogScope,
};
use airstrike_model::*;
use airstrike_sdk::ReportFormat;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use uuid::Uuid;

mod history;
pub use history::{RUN_PAGE_SIZE, RunHistory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Working,
    Preview,
    Frozen(Uuid),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Targets,
    Overview,
    Revisions,
    Revision(i32),
    Members,
    Events,
    Collection(Section),
    Detail(Section, String),
    Bindings,
    Matrix(Matrix),
    Spec(Matrix, String),
    SpecCell(Matrix, String, String, String),
    Grid(Matrix),
    Configuration(Matrix, String),
    Cell(Matrix, String),
    Plan(Option<Uuid>),
    Runs,
    Run(Uuid),
    Job(Uuid, Uuid),
    Attempt(Uuid, Uuid, Uuid),
    Logs(LogScope),
    Report(Uuid, ReportFormat),
    Replay(Uuid),
    Calibration(Uuid),
    ReferenceHistory(Box<Subject>),
    Models(Option<String>),
    Incidents,
    Incident(Uuid),
}

impl Page {
    pub fn root(workspace: Workspace) -> Self {
        match workspace {
            Workspace::Overview => Self::Overview,
            Workspace::Matrix => Self::Matrix(Matrix::Working),
            Workspace::Cases => Self::Collection(Section::Cases),
            Workspace::Campaigns => Self::Collection(Section::Campaigns),
            Workspace::Runs => Self::Runs,
            Workspace::Hosts => Self::Collection(Section::Hosts),
            Workspace::Agents => Self::Collection(Section::Agents),
            Workspace::Programs => Self::Collection(Section::Programs),
            Workspace::Incidents => Self::Incidents,
        }
    }

    pub fn workspace(&self) -> Workspace {
        match self {
            Self::Matrix(_)
            | Self::Spec(..)
            | Self::SpecCell(..)
            | Self::Grid(_)
            | Self::Configuration(..)
            | Self::Cell(_, _) => Workspace::Matrix,
            Self::Collection(section) | Self::Detail(section, _) => match section {
                Section::Hosts | Section::Resources => Workspace::Hosts,
                Section::Cases => Workspace::Cases,
                Section::Campaigns => Workspace::Campaigns,
                Section::Agents => Workspace::Agents,
                Section::Programs => Workspace::Programs,
                _ => Workspace::Matrix,
            },
            Self::Bindings => Workspace::Hosts,
            Self::Plan(_)
            | Self::Runs
            | Self::Run(_)
            | Self::Job(..)
            | Self::Attempt(..)
            | Self::Logs(_)
            | Self::Report(..)
            | Self::Calibration(_)
            | Self::ReferenceHistory(_)
            | Self::Replay(_) => Workspace::Runs,
            Self::Models(_) => Workspace::Agents,
            Self::Incidents | Self::Incident(_) => Workspace::Incidents,
            _ => Workspace::Overview,
        }
    }

    pub fn run_id(&self) -> Option<Uuid> {
        match self {
            Self::Run(run)
            | Self::Plan(Some(run))
            | Self::Job(run, _)
            | Self::Attempt(run, ..)
            | Self::Report(run, _)
            | Self::Calibration(run)
            | Self::Replay(run)
            | Self::Matrix(Matrix::Frozen(run))
            | Self::Spec(Matrix::Frozen(run), _)
            | Self::SpecCell(Matrix::Frozen(run), ..)
            | Self::Grid(Matrix::Frozen(run))
            | Self::Configuration(Matrix::Frozen(run), _)
            | Self::Cell(Matrix::Frozen(run), _) => Some(*run),
            Self::Logs(scope) => Some(scope.run),
            Self::ReferenceHistory(subject) => Some(subject.run),
            _ => None,
        }
    }
}

pub struct Route {
    pub page: Page,
    pub position: Position,
}

impl Route {
    pub fn new(page: Page) -> Self {
        Self {
            page,
            position: Position::default(),
        }
    }
}

#[derive(Clone)]
pub enum MatrixDraft {
    New,
    Edit(String),
    Generate(String),
    OneVariant(String),
}

/// The coordinate survives sorting, paging and revisions. Always resolve it
/// against the displayed definition before inspecting or writing a cell.
pub(crate) fn matrix_row_id(config: &airstrike_model::Labels) -> String {
    serde_json::to_string(config).expect("configuration is a string map")
}

pub(crate) fn matrix_row<'a>(
    definition: &airstrike_model::Definition,
    matrix: &'a airstrike_model::SpecMatrix,
    id: &str,
) -> Option<(usize, std::borrow::Cow<'a, airstrike_model::MatrixVariant>)> {
    let config = serde_json::from_str(id).ok()?;
    let (ordinal, row) = matrix.saved_row(definition, &config)?;
    Some((ordinal.try_into().ok()?, row))
}

/// Operations that appear in the active row or page's action list.
#[derive(Clone)]
pub enum Command {
    Go(Page),
    Target(Uuid),
    NewTarget,
    EditTarget,
    Member(Option<Uuid>),
    Revoke(Uuid),
    Add(Section, Option<Value>),
    Edit(Section, String, bool),
    Step(String, Option<String>),
    RemoveStep(String, String),
    Tick,
    SetIntent,
    BulkTick,
    MatrixOffset(usize),
    Design(MatrixDraft),
    RetireMatrix(String),
    Remove(Section, String),
    Duplicate(Section, String),
    Definition(Option<i32>),
    CloneProgram(String),
    Probe(String),
    Scope(Box<LaunchScope>),
    Preview(Box<LaunchScope>),
    Start,
    Control(Uuid, Option<Uuid>, CommandKind),
    Review(Box<Subject>),
    ExportReport(Uuid, ReportFormat),
    ExportArtifact(Uuid, Uuid),
    Follow,
    MoreRuns,
    FindRun,
    Older,
    Newer,
    Chat(String),
    ChooseAgent,
    Compose(String, String),
    Interrupt(String),
    Model(String, Provider, String, String),
    Decide(Uuid, IncidentCommand),
    Inspect,
}

impl Command {
    pub fn preview(scope: LaunchScope) -> Self {
        Self::Preview(Box::new(scope))
    }
    pub fn scope(scope: LaunchScope) -> Self {
        Self::Scope(Box::new(scope))
    }
}

#[derive(Default)]
pub struct Session {
    pub me: Option<Me>,
    pub targets: Vec<Target>,
    pub catalog: Catalog,
    pub activity: Option<Activity>,
}

pub struct Activity {
    pub target: Uuid,
    pub open_runs: usize,
    pub latest: Option<(State, Counts)>,
}

/// Page through redacted event sequences and retain a bounded tail. Returning
/// to older output starts at an earlier server cursor, even after a long run.
pub struct LogFeed {
    pub scope: LogScope,
    pub follow: bool,
    pub rows: VecDeque<LogEntry>,
    pub after: i64,
    pub more: bool,
    pub gap: bool,
    start: i64,
    older: Vec<i64>,
}

impl LogFeed {
    pub fn new(scope: LogScope) -> Self {
        Self {
            scope,
            follow: true,
            rows: VecDeque::new(),
            after: 0,
            more: false,
            gap: false,
            start: 0,
            older: vec![],
        }
    }

    pub fn append(&mut self, requested: i64, page: LogPage) -> bool {
        if requested != self.after {
            return false;
        }
        self.more = page.more;
        for row in page.entries {
            if row.run_id != self.scope.run
                || self.scope.job.is_some_and(|job| Some(job) != row.job_id)
                || self
                    .scope
                    .attempt
                    .is_some_and(|id| Some(id) != row.attempt_id)
                || row.sequence <= self.after
            {
                continue;
            }
            self.after = row.sequence;
            self.rows.push_back(row);
        }
        self.after = self.after.max(page.next);
        if self.more && self.after == requested {
            self.gap = true;
            self.follow = false;
            self.more = false;
        }
        while self.rows.len() > 500 {
            self.older.push(self.start);
            for row in self.rows.drain(..100) {
                self.start = row.sequence;
            }
        }
        true
    }

    pub fn has_older(&self) -> bool {
        !self.older.is_empty()
    }

    pub fn page(&mut self, older: bool) -> bool {
        if older {
            let Some(after) = self.older.pop() else {
                return false;
            };
            self.start = after;
        } else {
            if !self.more {
                return false;
            }
            self.older.push(self.start);
            self.start = self.after;
        }
        self.follow = false;
        self.after = self.start;
        self.rows.clear();
        self.more = false;
        self.gap = false;
        true
    }
}

#[derive(Default)]
pub struct Store {
    pub detail: Option<Box<TargetDetail>>,
    pub history: RunHistory,
    runs: VecDeque<Box<Run>>,
    pub revisions: Vec<Revision>,
    pub historical: Option<(i32, Definition)>,
    pub bindings: Vec<Binding>,
    pub probes: HashMap<String, ProbeResult>,
    pub members: Vec<Member>,
    pub preview: Option<Box<Plan>>,
    pub requested_scope: Option<LaunchScope>,
    pub preview_error: Option<String>,
    pub working: Option<Box<Plan>>,
    pub logs: Option<LogFeed>,
    pub report: Option<(Uuid, ReportFormat, String)>,
    pub replay: Option<(Uuid, Assessment)>,
    pub calibration: Option<Calibration>,
    pub reference_history: Option<(Box<Subject>, Vec<JudgeReference>)>,
    pub events: VecDeque<Event>,
    pub event_cursor: i64,
    pub incidents: Vec<Incident>,
    pub providers: Vec<ProviderCatalog>,
    pub messages: HashMap<String, Vec<Message>>,
}

impl Store {
    pub fn launchable(&self) -> Option<&Plan> {
        let target = &self.detail.as_ref()?.target;
        self.preview.as_deref().filter(|plan| {
            !target.archived
                && target.access != Access::Viewer
                && plan.target_id == target.id
                && plan.revision == target.revision
                && !plan.truncated
                && !plan.assignments.is_empty()
                && !plan.digest.is_empty()
        })
    }

    /// Keep open work ahead of history while retaining the server's order
    /// within both groups. Details prefetch only the first three runs.
    pub fn related(&self, section: Section, key: &str) -> Vec<&RunSummary> {
        let mut runs = self
            .history
            .rows
            .iter()
            .filter(|run| match section {
                Section::Hosts => run.scope.host == key || run.hosts.iter().any(|h| h == key),
                Section::Cases => run.cases.iter().any(|c| c == key),
                Section::Campaigns => run.scope.campaign == key,
                _ => false,
            })
            .collect::<Vec<_>>();
        runs.sort_by_key(|run| run.status.terminal());
        runs
    }

    pub fn run(&self, id: Uuid) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id).map(Box::as_ref)
    }

    pub fn put_run(&mut self, run: Box<Run>) {
        if self
            .detail
            .as_ref()
            .is_none_or(|d| d.target.id != run.target_id)
        {
            return;
        }
        if self
            .run(run.id)
            .is_some_and(|prior| prior.revision > run.revision)
        {
            return;
        }
        self.runs.retain(|r| r.id != run.id);
        self.history
            .merge(run.target_id, [RunSummary::from(run.as_ref())]);
        self.runs.push_front(run);
        self.runs.truncate(4);
    }

    pub fn plan(&self, source: Matrix) -> Option<&Plan> {
        match source {
            Matrix::Working => self.working.as_deref(),
            Matrix::Preview => self.preview.as_deref(),
            Matrix::Frozen(run) => self.run(run).map(|r| &r.plan),
        }
    }

    pub fn set_detail(&mut self, next: Box<TargetDetail>) {
        if self
            .detail
            .as_ref()
            .is_none_or(|prior| prior.target.revision != next.target.revision)
        {
            self.working = None;
            self.probes.clear();
        }
        if next.target.access != Access::Owner {
            self.members.clear();
        }
        self.detail = Some(next);
    }

    pub fn append_events(&mut self, page: EventPage) -> bool {
        let before = self.event_cursor;
        for event in page.entries {
            if event.sequence <= self.event_cursor {
                continue;
            }
            if event.kind == "judge_reference.recorded" {
                if self
                    .calibration
                    .as_ref()
                    .is_some_and(|c| Some(c.run_id) == event.run_id)
                {
                    self.calibration = None;
                }
                if self
                    .reference_history
                    .as_ref()
                    .is_some_and(|(s, _)| Some(s.run) == event.run_id)
                {
                    self.reference_history = None;
                }
            }
            self.event_cursor = event.sequence;
            self.events.push_back(event);
        }
        self.event_cursor = self.event_cursor.max(page.next);
        self.events.drain(..self.events.len().saturating_sub(500));
        self.event_cursor > before
    }

    /// Fill a short backward window on demand. Never let a history response
    /// consume newer events that still need to invalidate the live workspace.
    pub fn prepend_events(&mut self, page: EventPage) {
        for event in page.entries.into_iter().rev() {
            if event.sequence <= self.event_cursor
                && self
                    .events
                    .front()
                    .is_none_or(|e| event.sequence < e.sequence)
            {
                self.events.push_front(event);
            }
        }
        self.events.drain(..self.events.len().saturating_sub(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_round_trip_with_correct_active_sidebar() {
        for ws in Workspace::ALL {
            assert_eq!(Page::root(ws).workspace(), ws);
        }
    }

    #[test]
    fn command_reply_never_replaces_a_newer_or_another_targets_run() {
        let mut store = Store::default();
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::new_v4();
        let id = detail.target.id;
        store.set_detail(Box::new(detail));
        for (target_id, revision) in [(id, 4), (id, 3), (Uuid::new_v4(), 7)] {
            store.put_run(Box::new(Run {
                target_id,
                revision,
                ..Run::default()
            }));
        }
        assert_eq!(store.run(Uuid::nil()).unwrap().revision, 4);
    }

    #[test]
    fn log_tail_rejects_late_pages_and_remembers_older_offsets() {
        let scope = LogScope {
            run: Uuid::new_v4(),
            job: None,
            attempt: None,
        };
        let mut feed = LogFeed::new(scope);
        let page = |after| LogPage {
            entries: (after + 1..=after + 100)
                .map(|sequence| LogEntry {
                    run_id: scope.run,
                    sequence,
                    ..LogEntry::default()
                })
                .collect(),
            next: after + 100,
            more: true,
        };
        for i in 0..7 {
            assert!(feed.append(i * 100, page(i * 100)));
        }
        assert_eq!(feed.after, 700);
        assert_eq!(feed.rows.len(), 500);
        assert!(!feed.append(600, page(600)));
        assert!(feed.page(true));
        assert_eq!(feed.after, 100);
        assert!(!feed.follow);
        assert!(feed.append(100, page(100)));
        assert_eq!(feed.rows[0].sequence, 101);
        assert!(feed.page(false));
        assert_eq!(feed.after, 200);
    }
}
