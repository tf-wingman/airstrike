//! Non-blocking SDK request queue. Changing Target or completing a mutation
//! invalidates stale snapshots. An uncertain write stays bound to its original
//! body, key and Target across reconnects.

use crate::{review::Subject, state::RUN_PAGE_SIZE};
use airstrike_model::*;
use airstrike_sdk::{Client, Error, EventQuery, LogQuery, ReportFormat};
use futures::{StreamExt, TryStreamExt, stream};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LogScope {
    pub run: Uuid,
    pub job: Option<Uuid>,
    pub attempt: Option<Uuid>,
}

#[derive(Clone, PartialEq)]
pub enum Fetch {
    Login,
    Targets,
    Activity(Uuid),
    Summary { opening: bool, active: Vec<Uuid> },
    MoreRuns(Uuid),
    FindRun(Uuid),
    Revisions,
    Revision(i32),
    Bindings,
    Members,
    Plan(LaunchScope),
    Matrix,
    Run(Uuid),
    Logs(LogScope, i64),
    Report(Uuid, ReportFormat),
    Artifact(Uuid, Uuid, PathBuf),
    Replay(Uuid),
    Calibration(Uuid),
    ReferenceHistory(Box<Subject>),
    Events(i64),
    RecentEvents(i64),
    Incidents,
    Models,
    Messages(String),
}

#[derive(Clone)]
pub enum Change {
    Create(CreateTarget),
    Update(UpdateTarget),
    Definition(Box<SaveDefinition>),
    Probe(ProbeRequest),
    Membership(Uuid, ChangeMembership),
    Start(StartRun),
    Control(Uuid, Control),
    Reference(Box<Subject>, Verdict, String),
    Incident(Uuid, IncidentAction),
    Message(SendMessage),
    Interrupt(String),
}

#[derive(Clone)]
pub struct Write {
    pub id: Uuid,
    pub change: Change,
}

#[derive(Default)]
pub struct Snapshot {
    pub detail: Box<TargetDetail>,
    pub runs: Vec<RunSummary>,
    pub extra: Vec<RunSummary>,
    pub cursor: Option<i64>,
}

pub enum Reply {
    Login(Me, Catalog, Vec<Target>),
    Targets(Vec<Target>),
    Activity(Uuid, usize, Option<(State, Counts)>),
    Summary(Snapshot),
    MoreRuns(Uuid, Vec<RunSummary>),
    FoundRun(Box<RunSummary>),
    Revisions(Vec<Revision>),
    Revision(i32, Definition),
    Bindings(Vec<Binding>),
    Members(Vec<Member>),
    Plan(Box<Plan>),
    Matrix(Box<Plan>),
    Run(Box<Run>),
    Logs(LogScope, i64, LogPage),
    Report(Uuid, ReportFormat, String),
    Artifact(PathBuf, Vec<u8>),
    Replay(Uuid, Assessment),
    Calibration(Calibration),
    ReferenceHistory(Box<Subject>, Vec<JudgeReference>),
    Events(EventPage),
    RecentEvents(EventPage),
    Incidents(Vec<Incident>),
    Models(Vec<ProviderCatalog>),
    Messages(String, Vec<Message>),
    Created(Target),
    Updated(Target),
    Saved(Box<TargetDetail>),
    Probe(ProbeResult),
    Started(Box<Run>),
    Controlled(Uuid, Box<Run>),
    ReferenceRecorded,
    Incident(Incident),
    Sent(Message),
    Interrupted,
}

impl Fetch {
    async fn get(&self, client: &Client, target: Option<Uuid>) -> Result<Reply, Error> {
        let id = || target.expect("Target-scoped reads must be dispatched with a Target");
        Ok(match self {
            Self::Login => {
                let (me, catalog, targets) =
                    tokio::try_join!(client.me(), client.catalog(), client.targets())?;
                Reply::Login(me, catalog, targets)
            }
            Self::Targets => Reply::Targets(client.targets().await?),
            Self::Activity(selected) => {
                let (runs, open) = tokio::try_join!(
                    client.runs_page(*selected, 1, None),
                    client.open_runs(*selected)
                )?;
                let latest = runs.into_iter().next().map(|run| (run.status, run.counts));
                Reply::Activity(*selected, open.len(), latest)
            }
            Self::Summary { opening, active } => {
                // Capture the tail first. Anything committed while fetching
                // the initial workspace will arrive through the live stream.
                let cursor = if *opening {
                    Some(client.event_cursor(id()).await?)
                } else {
                    None
                };
                let (detail, runs, mut extra) = tokio::try_join!(
                    client.target(id()),
                    client.runs_page(id(), RUN_PAGE_SIZE + 1, None),
                    client.open_runs(id())
                )?;
                // Older jobs can finish outside the latest page. Refresh only
                // previously unfinished runs missing from both current reads.
                let seen = runs
                    .iter()
                    .take(usize::from(RUN_PAGE_SIZE))
                    .chain(&extra)
                    .map(|r| r.id)
                    .collect::<HashSet<_>>();
                let completed =
                    stream::iter(active.iter().copied().filter(|run| !seen.contains(run)))
                        .map(|run| client.run_summary(id(), run))
                        .buffer_unordered(4)
                        .try_collect::<Vec<_>>()
                        .await?;
                extra.extend(completed);
                Reply::Summary(Snapshot {
                    detail: Box::new(detail),
                    runs,
                    extra,
                    cursor,
                })
            }
            Self::MoreRuns(before) => Reply::MoreRuns(
                *before,
                client
                    .runs_page(id(), RUN_PAGE_SIZE + 1, Some(*before))
                    .await?,
            ),
            Self::FindRun(run) => Reply::FoundRun(Box::new(client.run_summary(id(), *run).await?)),
            Self::Revisions => Reply::Revisions(client.revisions(id()).await?),
            Self::Revision(rev) => Reply::Revision(*rev, client.revision(id(), *rev).await?),
            Self::Bindings => Reply::Bindings(client.bindings(id()).await?),
            Self::Members => Reply::Members(client.members(id()).await?),
            Self::Plan(scope) => Reply::Plan(Box::new(client.preview(id(), scope).await?)),
            Self::Matrix => Reply::Matrix(Box::new(
                client.preview(id(), &LaunchScope::default()).await?,
            )),
            Self::Run(run) => Reply::Run(Box::new(client.run(id(), *run).await?)),
            Self::Logs(scope, after) => {
                let query = LogQuery {
                    job_id: scope.job,
                    attempt_id: scope.attempt,
                    after: *after,
                    ..LogQuery::default()
                };
                Reply::Logs(*scope, *after, client.logs(id(), scope.run, &query).await?)
            }
            Self::Report(run, format) => {
                Reply::Report(*run, *format, client.report(id(), *run, *format).await?)
            }
            Self::Artifact(run, file, path) => {
                Reply::Artifact(path.clone(), client.artifact(id(), *run, *file).await?)
            }
            Self::Replay(run) => Reply::Replay(*run, client.replay(id(), *run).await?),
            Self::Calibration(run) => Reply::Calibration(client.calibration(id(), *run).await?),
            Self::ReferenceHistory(s) => Reply::ReferenceHistory(
                s.clone(),
                client
                    .calibration_history(id(), s.run, &s.key, s.trial)
                    .await?,
            ),
            Self::Events(after) => Reply::Events(
                client
                    .events(
                        id(),
                        &EventQuery {
                            after: *after,
                            limit: 250,
                            wait_ms: 3000,
                        },
                    )
                    .await?,
            ),
            Self::RecentEvents(after) => Reply::RecentEvents(
                client
                    .events(
                        id(),
                        &EventQuery {
                            after: *after,
                            limit: 500,
                            wait_ms: 0,
                        },
                    )
                    .await?,
            ),
            Self::Incidents => Reply::Incidents(client.incidents(id()).await?),
            Self::Models => Reply::Models(client.models(id()).await?),
            Self::Messages(agent) => {
                Reply::Messages(agent.clone(), client.messages(id(), Some(agent)).await?)
            }
        })
    }
}

impl Write {
    async fn send(&self, client: &Client, target: Option<Uuid>) -> Result<Reply, Error> {
        let id = || target.expect("Target-scoped writes must be dispatched with a Target");
        let client = client.with_key(self.id);
        Ok(match &self.change {
            Change::Create(body) => Reply::Created(client.create_target(body).await?),
            Change::Update(body) => Reply::Updated(client.update_target(id(), body).await?),
            Change::Definition(body) => {
                Reply::Saved(Box::new(client.save_definition(id(), body).await?))
            }
            Change::Probe(body) => Reply::Probe(client.probe(id(), body).await?),
            Change::Membership(person, body) => {
                Reply::Members(client.change_membership(id(), *person, body).await?)
            }
            Change::Start(body) => Reply::Started(Box::new(client.start_run(id(), body).await?)),
            Change::Control(run, body) => {
                Reply::Controlled(*run, Box::new(client.control(id(), *run, body).await?))
            }
            Change::Reference(subject, verdict, reason) => {
                client
                    .record_reference(id(), subject.run, &subject.input(*verdict, reason))
                    .await?;
                Reply::ReferenceRecorded
            }
            Change::Incident(incident, body) => {
                Reply::Incident(client.incident_action(id(), *incident, body).await?)
            }
            Change::Message(body) => Reply::Sent(client.send_message(id(), body).await?),
            Change::Interrupt(agent) => {
                client.interrupt(id(), agent).await?;
                Reply::Interrupted
            }
        })
    }
}

pub enum Operation {
    Read(Fetch),
    Write(Arc<Write>),
}

pub struct Request {
    generation: u64,
    pub target: Option<Uuid>,
    pub operation: Operation,
}

pub struct Completion {
    pub request: Request,
    pub result: Result<Reply, Error>,
}

impl Request {
    pub async fn execute(self, client: Client) -> Completion {
        let result = match &self.operation {
            Operation::Read(fetch) => fetch.get(&client, self.target).await,
            Operation::Write(write) => write.send(&client, self.target).await,
        };
        Completion {
            request: self,
            result,
        }
    }
}

#[derive(Default)]
pub struct Queue {
    target: Option<Uuid>,
    generation: u64,
    reads: Vec<Fetch>,
    pending: Option<Arc<Write>>,
    pub uncertain: Option<Arc<Write>>,
    pub stale: bool,
    pub outgoing: VecDeque<Request>,
}

impl Queue {
    pub fn target(&self) -> Option<Uuid> {
        self.target
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn loading(&self) -> bool {
        self.reads.iter().any(|q| !matches!(q, Fetch::Events(_)))
    }
    pub fn downloading(&self) -> bool {
        self.reads.iter().any(|q| matches!(q, Fetch::Artifact(..)))
    }
    pub fn previewing(&self) -> bool {
        self.reads.iter().any(|q| matches!(q, Fetch::Plan(_)))
    }

    pub fn revoke(&mut self) {
        self.pending = None;
        self.uncertain = None;
        self.invalidate();
        self.target = None;
        self.stale = true;
    }

    pub fn switch(&mut self, target: Option<Uuid>) -> Result<(), &'static str> {
        if self.busy() {
            return Err("Wait for the pending request before switching Targets");
        }
        if self.uncertain.is_some() {
            return Err("Reconcile the pending request before switching Targets");
        }
        self.invalidate();
        self.target = target;
        self.stale = false;
        Ok(())
    }

    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.reads.clear();
        self.outgoing.clear();
    }

    pub fn read(&mut self, fetch: Fetch) {
        if self.target.is_none()
            && !matches!(fetch, Fetch::Targets | Fetch::Login | Fetch::Activity(_))
        {
            return;
        }
        if matches!(fetch, Fetch::Activity(_)) && self.target.is_some() {
            return;
        }
        if self.reads.contains(&fetch)
            || matches!(fetch, Fetch::Summary { .. })
                && self
                    .reads
                    .iter()
                    .any(|q| matches!(q, Fetch::Summary { .. }))
        {
            return;
        }
        self.reads.push(fetch.clone());
        self.enqueue(Operation::Read(fetch));
    }

    pub fn write(&mut self, change: Change) -> Result<(), &'static str> {
        if self.uncertain.is_some() {
            return Err("Reconcile your previous request with R first");
        }
        if self.target.is_none() != matches!(change, Change::Create(_)) {
            return Err("Select a Target first");
        }
        self.submit(Arc::new(Write {
            id: Uuid::new_v4(),
            change,
        }))
    }

    fn enqueue(&mut self, operation: Operation) {
        self.outgoing.push_back(Request {
            generation: self.generation,
            target: self.target,
            operation,
        });
    }

    fn submit(&mut self, write: Arc<Write>) -> Result<(), &'static str> {
        if self.busy() {
            return Err("A request is already pending");
        }
        if self.stale {
            return Err("Reconnect and refresh before submitting a change");
        }
        self.pending = Some(write.clone());
        self.enqueue(Operation::Write(write));
        Ok(())
    }

    pub fn reconcile(&mut self) -> Result<(), &'static str> {
        let write = self.uncertain.clone().ok_or("No uncertain request")?;
        self.submit(write)?;
        self.uncertain = None;
        Ok(())
    }

    /// Replies that completed after a switch can never repopulate a new
    /// Target. A successful mutation also supersedes all pre-write snapshots.
    pub fn accept(&mut self, reply: &Completion) -> bool {
        let request = &reply.request;
        if request.generation != self.generation || request.target != self.target {
            return false;
        }
        match &request.operation {
            Operation::Read(fetch) => {
                self.reads.retain(|prior| prior != fetch);
                if matches!(fetch, Fetch::Summary { .. } | Fetch::Login | Fetch::Targets) {
                    self.stale = reply.result.is_err();
                }
            }
            Operation::Write(write) => {
                if self.pending.as_ref().map(|r| r.id) != Some(write.id) {
                    return false;
                }
                self.pending = None;
                // A completed write cancels all earlier tasks. Preserve an
                // explicit evidence download in the same Target only.
                let download = self
                    .reads
                    .iter()
                    .find(|q| matches!(q, Fetch::Artifact(..)))
                    .cloned();
                self.invalidate();
                if let Some(fetch) = download {
                    self.read(fetch);
                }
                if reply.result.as_ref().is_err_and(|e| e.is_uncertain()) {
                    self.uncertain = Some(write.clone());
                    self.stale = true;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_exports_survive_refreshes_and_never_cross_target_switches() {
        let mut queue = Queue::default();
        queue.switch(Some(Uuid::new_v4())).unwrap();
        let download = Fetch::Artifact(Uuid::new_v4(), Uuid::new_v4(), "evidence.log".into());
        queue.read(download.clone());
        let first = queue.outgoing.pop_front().unwrap();
        queue.write(Change::Probe(ProbeRequest::default())).unwrap();
        let request = queue.outgoing.pop_front().unwrap();
        assert!(queue.accept(&Completion {
            request,
            result: Ok(Reply::Probe(ProbeResult::default())),
        }));
        assert!(queue.downloading());
        let artifact = || Ok(Reply::Artifact("evidence.log".into(), vec![]));
        assert!(!queue.accept(&Completion {
            request: first,
            result: artifact()
        }));
        let restarted = queue.outgoing.pop_front().unwrap();
        assert!(matches!(&restarted.operation, Operation::Read(fetch) if *fetch == download));
        queue.switch(None).unwrap();
        assert!(!queue.downloading());
        assert!(!queue.accept(&Completion {
            request: restarted,
            result: artifact()
        }));
    }

    #[test]
    fn late_responses_and_duplicate_refreshes_are_discarded_even_after_a_round_trip() {
        let mut queue = Queue::default();
        let target = Some(Uuid::new_v4());
        queue.switch(target).unwrap();
        queue.read(Fetch::Summary {
            opening: true,
            active: vec![],
        });
        queue.read(Fetch::Summary {
            opening: true,
            active: vec![],
        });
        assert_eq!(queue.outgoing.len(), 1);
        let request = queue.outgoing.pop_front().unwrap();
        queue.switch(None).unwrap();
        queue.switch(target).unwrap();
        let response = Completion {
            request,
            result: Ok(Reply::Summary(Snapshot::default())),
        };
        assert!(!queue.accept(&response));
    }

    #[test]
    fn a_pending_command_is_bound_to_its_exact_target_and_blocks_double_submission() {
        let mut queue = Queue::default();
        let change = Change::Start(StartRun::default());
        assert!(queue.write(change.clone()).is_err());
        queue.switch(Some(Uuid::new_v4())).unwrap();
        queue.write(change.clone()).unwrap();
        assert!(queue.write(change).is_err());
        assert!(queue.switch(None).is_err());
        let request = queue.outgoing.pop_front().unwrap();
        let done = Completion {
            request,
            result: Ok(Reply::Started(Box::default())),
        };
        assert!(queue.accept(&done));
        assert!(!queue.busy());
        assert!(!queue.accept(&done));
        queue.switch(None).unwrap();
    }

    #[test]
    fn a_retry_preserves_the_request_identity_and_requires_fresh_state() {
        let mut queue = Queue::default();
        queue.switch(Some(Uuid::new_v4())).unwrap();
        let write = Arc::new(Write {
            id: Uuid::new_v4(),
            change: Change::Probe(ProbeRequest::default()),
        });
        queue.uncertain = Some(write.clone());
        queue.stale = true;
        assert!(queue.reconcile().is_err());
        assert!(queue.switch(None).is_err());
        queue.stale = false;
        queue.reconcile().unwrap();
        let Operation::Write(retry) = queue.outgoing.pop_front().unwrap().operation else {
            panic!()
        };
        assert!(Arc::ptr_eq(&write, &retry));
    }
}
