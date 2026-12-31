//! A single owner updates the checkpoint. Parallel tasks supervise isolated
//! invocations. Pausing stops new dispatches. Stopping drains active workers
//! before cleanup, including workers still collecting tests.

use anyhow::{Result, ensure};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, watch},
    task::{Id, JoinError, JoinSet},
};

use crate::{
    Campaign, Control,
    Outcome::*,
    Progress, RunResult, Start, VariantResult, Workspace,
    checkpoint::{State, Store},
    plan::Phase,
    worker::{Receipt, Worker},
};

impl VariantResult {
    /// Let a report offer retry from the latest attempt. Resource holds and
    /// remaining time are checked against the frozen checkpoint on request.
    pub fn retry_candidate(&self) -> bool {
        if self.native_id.is_empty() {
            self.retry_manual()
        } else {
            self.retry_native()
        }
    }

    fn retry_native(&self) -> bool {
        if self.outcome == Passed {
            return false;
        }
        let Some(last) = self.attempts.last() else {
            return true;
        };
        if last.outcome == Passed || last.cleanup.is_some_and(|o| o != Passed) {
            return false;
        }
        // A reviewer cannot supply a missing native result. Wait only when
        // the runner succeeded and the automated observations support it.
        let awaiting_review = last
            .checks
            .iter()
            .any(|c| c.required && !c.manual_by.is_empty() && c.manual.is_none());
        !awaiting_review
            || !last.started
            || last.native_outcome != Some(Passed)
            || last.checks.iter().any(|c| {
                c.manual_by.is_empty() && (c.outcome == Failed || c.required && c.outcome != Passed)
            })
    }

    fn retry_manual(&self) -> bool {
        self.native_id.is_empty()
            && self.attempts.last().is_some_and(|a| {
                a.started
                    && a.outcome != Passed
                    && a.cleanup.is_none_or(|o| o == Passed)
                    && a.checks.iter().all(|c| c.manual.is_some())
            })
    }
}

impl Campaign {
    /// Read the original result and check retry eligibility under the same
    /// lock. Discard the proposed queue without dispatching or saving it.
    pub fn read_retry_checkpoint(&self, workspace: &Workspace) -> Result<(RunResult, bool)> {
        let (_store, mut state) = Store::open(self, workspace)?;
        let eligible = state.run.terminal()
            && (state.queue_native_retries(self) > 0
                || state.run.results.iter().any(VariantResult::retry_manual));
        Ok((state.run, eligible))
    }
}

impl State {
    fn recover(&mut self, c: &Campaign, ws: &Workspace) -> Result<bool> {
        let mut interrupted = false;
        for index in 0..self.batches.len() {
            if let Some(serial) = self.batches[index].active {
                match Receipt::load(ws, serial, c.limits.max_bytes) {
                    Ok(receipt) => self.receive(c, index, receipt)?,
                    Err(_) => {
                        self.uncertain(c, index);
                        interrupted = true;
                    }
                }
            }
        }
        Ok(interrupted)
    }

    fn queue_native_retries(&mut self, campaign: &Campaign) -> usize {
        let (wall, runner) = remaining(campaign, &self.run, &BTreeMap::new());
        if wall.is_zero() || runner.is_zero() {
            return 0;
        }
        let mut count = 0;
        for batch in self.batches.iter_mut().filter(|b| !b.held(&self.run)) {
            batch.remaining = batch
                .members
                .iter()
                .copied()
                .filter(|m| self.run.results[m.row].retry_native())
                .collect();
            if !batch.remaining.is_empty() {
                count += batch.remaining.len();
                batch.phase = Phase::Collect;
            }
        }
        count
    }

    fn retry(&mut self, campaign: &Campaign) -> Result<bool> {
        ensure!(self.run.terminal(), "Recover pending work before retrying");
        let mut count = self.queue_native_retries(campaign);
        count += self.retry_fixtures(campaign);
        // A completed manual observation belongs to its attempt. A retry
        // opens a fresh sheet without launching a native process.
        for row in &mut self.run.results {
            if row.retry_manual()
                && let Some(case) = campaign.cases.iter().find(|c| c.id == row.case_id)
            {
                row.record(case, None, None, &[])?;
                count += 1;
            }
        }
        self.run.event(
            "executor",
            None,
            0,
            "",
            format!("Retry requested for {count} eligible assignments"),
            "",
        );
        Ok(count > 0)
    }

    // A successful prerequisite can have prepared a shared directory that
    // was released at the end of the previous attempt. Recreate it only for
    // explicitly selected dependencies with the same target and resource.
    fn retry_fixtures(&mut self, c: &Campaign) -> usize {
        let mut pending: Vec<_> = self
            .batches
            .iter()
            .enumerate()
            .filter_map(|(i, batch)| (batch.phase == Phase::Collect).then_some(i))
            .collect();
        let mut count = 0;
        while let Some(index) = pending.pop() {
            let target = self.batches[index].target;
            let child = &c.profiles[self.batches[index].profile];
            if child.resources.is_empty() || child.depends_on.is_empty() {
                continue;
            }
            for (i, setup) in self.batches.iter_mut().enumerate() {
                let profile = &c.profiles[setup.profile];
                if setup.phase == Phase::Done
                    && !setup.held(&self.run)
                    && setup.target == target
                    && child.depends_on.contains(&profile.id)
                    && profile
                        .resources
                        .iter()
                        .any(|id| child.resources.contains(id))
                    && setup
                        .members
                        .iter()
                        .all(|m| self.run.results[m.row].outcome == Passed)
                {
                    setup.remaining.clone_from(&setup.members);
                    setup.phase = Phase::Collect;
                    count += setup.remaining.len();
                    pending.push(i);
                    self.run.event(
                        &c.targets[target].id,
                        None,
                        0,
                        "",
                        format!(
                            "Recreate shared fixture for {} using {}",
                            child.id, profile.id
                        ),
                        "",
                    );
                }
            }
        }
        count
    }

    fn notify(&self, c: &Campaign, progress: &mpsc::UnboundedSender<Progress>) {
        let run = &self.run;
        let Some(event) = run.events.last() else {
            return;
        };
        let pending: usize = self.batches.iter().map(|b| b.remaining.len()).sum();
        let active = self
            .batches
            .iter()
            .filter(|b| b.active.is_some())
            .map(|batch| {
                let first = &run.results[batch.remaining[0].row];
                format!(
                    "{} / {} / {:?} / {} · {} ({} selected)",
                    c.targets[batch.target].id,
                    c.profiles[batch.profile].id,
                    batch.phase,
                    first.case_id,
                    first.variant_id,
                    batch.remaining.len()
                )
            })
            .collect();
        let _ = progress.send(Progress {
            state: run.state.clone(),
            total: run.results.len(),
            completed: run.results.len().saturating_sub(pending),
            blocked: run.results.iter().filter(|r| r.outcome == Blocked).count(),
            active,
            cleanup: run
                .issues
                .iter()
                .filter(|s| s.contains("cleanup") || s.contains("Cleanup"))
                .cloned()
                .collect(),
            event: event.clone(),
        });
    }

    fn block(&mut self, c: &Campaign, index: usize, reason: &str) {
        let batch = &mut self.batches[index];
        self.run.event(
            &c.targets[batch.target].id,
            None,
            0,
            "",
            format!("Blocked {}. {reason}", c.profiles[batch.profile].id),
            "",
        );
        batch.finish(&mut self.run, Blocked, reason);
    }

    fn cancel_pending(&mut self, outcome: crate::Outcome, reason: &str) {
        for batch in &mut self.batches {
            if batch.active.is_none() && batch.phase != Phase::Done {
                batch.finish(&mut self.run, outcome, reason);
            }
        }
    }

    fn dispatchable(&mut self, c: &Campaign, next_target: &mut usize) -> Option<usize> {
        // Prefer the least busy ready target. Rotate ties even when there are
        // fewer slots than targets. Only reorder indices, never saved batches.
        let mut active = vec![0usize; c.targets.len()];
        let mut pending = Vec::new();
        for (index, batch) in self.batches.iter().enumerate() {
            if batch.active.is_some() {
                active[batch.target] += 1;
            } else if batch.phase != Phase::Done {
                pending.push(index);
            }
        }
        pending.sort_by_key(|&index| {
            let target = self.batches[index].target;
            (active[target], target < *next_target, target)
        });
        // Any acyclic chain has a ready member once earlier batches finish.
        // A missing dependency blocks only its own downstream work.
        loop {
            let mut changed = false;
            for &index in &pending {
                let batch = &self.batches[index];
                if batch.phase == Phase::Done {
                    continue;
                }
                match batch.ready(c, &self.batches, &self.run) {
                    Ok(true) => {
                        *next_target = (batch.target + 1) % c.targets.len();
                        return Some(index);
                    }
                    Ok(false) => (),
                    Err(error) => {
                        self.block(c, index, &error.to_string());
                        changed = true;
                    }
                }
            }
            if !changed {
                return None;
            }
        }
    }
}

fn remaining(
    c: &Campaign,
    run: &RunResult,
    active: &BTreeMap<Id, (usize, Instant)>,
) -> (Duration, Duration) {
    let wall = Duration::from_secs(c.limits.timeout_secs)
        .saturating_sub(Duration::from_millis(run.elapsed_ms));
    let mut runner = Duration::from_secs(c.limits.runner_secs)
        .saturating_sub(Duration::from_millis(run.runner_ms));
    for (_, started) in active.values() {
        runner = runner.saturating_sub(started.elapsed());
    }
    (wall, runner)
}

fn finish_dispatch(
    active: &mut BTreeMap<Id, (usize, Instant)>,
    run: &mut RunResult,
    joined: &Result<(Id, Result<Receipt>), JoinError>,
) -> Result<usize> {
    let id = match joined {
        Ok((id, _)) => *id,
        // User stops use the watch channel and return a receipt. Task
        // cancellation means the runtime is going away. Leave the last
        // checkpoint intact instead of assigning work to a dead worker.
        Err(error) if error.is_cancelled() => {
            anyhow::bail!("Worker task cancelled. Recover the last campaign checkpoint.")
        }
        Err(error) => error.id(),
    };
    let (index, started) = active.remove(&id).expect("worker must have a dispatch");
    // Reconciliation charges a receipt's own duration. A failed worker
    // has no receipt, so retain the cost already charged while active.
    if !matches!(joined, Ok((_, Ok(_)))) {
        run.runner_ms = run
            .runner_ms
            .saturating_add(started.elapsed().as_millis() as u64);
    }
    Ok(index)
}

/// Start, resume after interruption or retry one frozen campaign. A user or
/// enabled schedule must have authorized the run before calling this API.
pub async fn execute(
    campaign: Campaign,
    workspace: Workspace,
    start: Start,
    mut control: watch::Receiver<Control>,
    progress: mpsc::UnboundedSender<Progress>,
) -> Result<RunResult> {
    let c = &campaign;
    let ws = &workspace;
    let (store, mut state) = match start {
        Start::New => Store::create(c, ws)?,
        Start::Recover | Start::Retry => Store::open(c, ws)?,
    };
    let mut interrupted = false;
    match start {
        Start::New => state
            .run
            .event("executor", None, 0, "", "Frozen selection ready", ""),
        Start::Recover if state.run.terminal() => return Ok(state.run),
        Start::Recover => {
            interrupted = state.recover(c, ws)?;
            state.run.event(
                "executor",
                None,
                0,
                "",
                "Recovered saved work without replaying dispatched actions",
                "",
            );
        }
        Start::Retry => {
            if !state.retry(c)? {
                store.save(&state)?;
                state.notify(c, &progress);
                return Ok(state.run);
            }
        }
    }
    let initial = Duration::from_millis(state.run.elapsed_ms);
    let began = Instant::now();
    let mut active = BTreeMap::<Id, (usize, Instant)>::new();
    let mut next_target = 0;
    let mut tasks = JoinSet::new();
    let (cancel, _) = watch::channel(false);
    // Recovery reconciles receipts before entering this loop. A collection
    // that completed during a user stop can now have execution pending.
    let user_stop = (Skipped, "User stopped the run");
    let mut stopping = (state.run.state == "stopping").then_some(user_stop);
    let mut closed = false;
    loop {
        state.run.elapsed_ms = (initial + began.elapsed()).as_millis() as u64;
        let request = *control.borrow_and_update();
        let (wall, runner) = remaining(c, &state.run, &active);
        if stopping.is_none() {
            stopping = if request == Control::Stop || closed && request == Control::Pause {
                Some(user_stop)
            } else if wall.is_zero() {
                Some((Blocked, "Campaign time limit reached"))
            } else if runner.is_zero() {
                Some((Blocked, "Runner time budget exhausted"))
            } else {
                None
            };
            if let Some((outcome, reason)) = stopping {
                let _ = cancel.send(true);
                if outcome == Blocked {
                    state.run.issues.push(reason.into());
                }
                state.run.event("executor", None, 0, "", reason, "");
            }
        }
        // The collection process can finish just before its cancellation
        // signal. Drain its receipt, then stop the newly pending execution.
        if let Some((outcome, reason)) = stopping {
            state.cancel_pending(outcome, reason);
        }
        let finished = state.batches.iter().all(|b| b.phase == Phase::Done);
        let status = if finished {
            match stopping {
                Some((Skipped, _)) => "stopped",
                Some(_) => "interrupted",
                None if interrupted => "interrupted",
                None => "completed",
            }
        } else if matches!(stopping, Some((Skipped, _))) {
            "stopping"
        } else if matches!(request, Control::Pause | Control::Suspend) && stopping.is_none() {
            "paused"
        } else {
            "running"
        };
        if status != state.run.state {
            state.run.state = status.into();
            state
                .run
                .event("executor", None, 0, "", format!("Run {status}"), "");
        }
        state.release_unused(c, &store);

        let mut dispatch = None;
        if !finished
            && stopping.is_none()
            && request == Control::Run
            && active.len() < c.limits.parallel
        {
            if let Some(index) = state.dispatchable(c, &mut next_target) {
                let worker =
                    match Worker::prepare(c, ws, &store, &mut state, index, wall.min(runner)) {
                        Ok(worker) => worker,
                        Err(error) => {
                            state.block(c, index, &error.to_string());
                            continue;
                        }
                    };
                if *control.borrow() != Control::Run {
                    continue;
                }
                state.serial += 1;
                let batch = &mut state.batches[index];
                batch.active = Some(state.serial);
                state.run.event(
                    &c.targets[batch.target].id,
                    None,
                    0,
                    "",
                    format!(
                        "{:?} {} (invocation {})",
                        batch.phase, c.profiles[batch.profile].id, state.serial
                    ),
                    "",
                );
                dispatch = Some((index, worker));
            } else if active.is_empty() {
                for index in 0..state.batches.len() {
                    if state.batches[index].phase != Phase::Done {
                        state.block(c, index, "Circular prerequisite dependency");
                    }
                }
                continue;
            }
        }

        // Save the previous result and the next dispatch together before
        // starting any dependent process. Each receipt stays separate.
        // Pauses, waits and terminal states also pass this checkpoint.
        store.save(&state)?;
        state.notify(c, &progress);
        if finished || (request == Control::Suspend && active.is_empty()) {
            return Ok(state.run);
        }
        if let Some((index, worker)) = dispatch {
            let child = tasks.spawn(worker.run(cancel.subscribe()));
            active.insert(child.id(), (index, Instant::now()));
            if active.len() < c.limits.parallel {
                continue;
            }
        }

        // Charge each concurrently active native process against runner time.
        state.run.elapsed_ms = (initial + began.elapsed()).as_millis() as u64;
        let (wall, runner) = remaining(c, &state.run, &active);
        let deadline = wall.min(runner / active.len().max(1) as u32);
        tokio::select! {
            changed = control.changed(), if !closed && stopping.is_none() => { closed = changed.is_err(); }
            _ = tokio::time::sleep(deadline), if stopping.is_none() => {}
            Some(joined) = tasks.join_next_with_id(), if !active.is_empty() => {
                let index = finish_dispatch(&mut active, &mut state.run, &joined)?;
                match joined {
                    Ok((_, Ok(mut receipt))) => {
                        let serial = state.batches[index].active.unwrap();
                        if let Err(error) = receipt.persist(ws, serial, c, &state.batches[index]) {
                            receipt.process.files.retain(|name, _| !crate::is_screenshot(name));
                            state.run.issues.push(format!("Cannot save evidence for invocation {serial}. {error}"));
                        }
                        state.receive(c, index, receipt)?;
                    }
                    Ok((_, Err(error))) => state.block(c, index, &format!("Worker unavailable. {error}")),
                    Err(_) => {
                        state.uncertain(c, index);
                        interrupted = true;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::campaign;
    use std::path::PathBuf;

    fn sandbox() -> (tempfile::TempDir, Workspace) {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(PathBuf::new(), None, root.path().into());
        (root, ws)
    }

    async fn run(c: Campaign, ws: Workspace, start: Start, control: Control) -> RunResult {
        let (_tx, rx) = watch::channel(control);
        let (progress, _) = mpsc::unbounded_channel();
        execute(c, ws, start, rx, progress).await.unwrap()
    }

    #[test]
    fn parallel_slots_spread_across_ready_targets_before_reusing_one() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.targets = (0..6)
            .map(|i| crate::Target {
                id: format!("worker-{i}"),
                ..c.targets[0].clone()
            })
            .collect();
        let mut profile = c.profiles[0].clone();
        profile.id = "second".into();
        let mut case = c.cases[0].clone();
        case.id = "another".into();
        c.bindings.push(crate::Binding {
            case_id: case.id.clone(),
            profile_id: profile.id.clone(),
            ..c.bindings[0].clone()
        });
        c.selected.push(crate::Selection {
            case_id: case.id.clone(),
            ..c.selected[0].clone()
        });
        c.cases.push(case);
        c.profiles.push(profile);

        let (_store, mut state) = Store::create(&c, &ws).unwrap();
        let mut next_target = 0;
        // Even a single slot should visit each target before coming back
        // to execute a successfully collected profile.
        for target in 0..6 {
            let index = state.dispatchable(&c, &mut next_target).unwrap();
            assert_eq!(state.batches[index].target, target);
            state.batches[index].phase = Phase::Execute;
        }
        let mut first_idle = 0;
        for target in 0..6 {
            let index = state.dispatchable(&c, &mut next_target).unwrap();
            assert_eq!(state.batches[index].target, target);
            assert_eq!(state.batches[index].phase, Phase::Execute);
            state.batches[index].active = Some(target as u64 + 1);
            if target == 4 {
                first_idle = index;
            }
        }
        // A faster worker gets the next command while its peers are busy.
        state.batches[first_idle].phase = Phase::Done;
        state.batches[first_idle].active = None;
        let index = state.dispatchable(&c, &mut next_target).unwrap();
        assert_eq!(state.batches[index].target, 4);
    }

    #[tokio::test]
    async fn failed_dispatches_cannot_refund_elapsed_runner_time() {
        let mut c = campaign();
        c.limits.runner_secs = 1;
        for panic in [false, true] {
            let (mut run, _) = c.prepare().unwrap();
            let mut tasks = JoinSet::<Result<Receipt>>::new();
            let worker = tasks.spawn(async move {
                assert!(!panic, "synthetic worker panic");
                anyhow::bail!("synthetic upload error");
            });
            let started = Instant::now() - Duration::from_secs(1);
            let mut active = BTreeMap::from([(worker.id(), (3, started))]);
            assert!(remaining(&c, &run, &active).1.is_zero());
            let joined = tasks.join_next_with_id().await.unwrap();
            assert_eq!(joined.is_err(), panic);
            assert_eq!(finish_dispatch(&mut active, &mut run, &joined).unwrap(), 3);
            assert!(active.is_empty());
            assert!(remaining(&c, &run, &active).1.is_zero());
        }
    }

    #[tokio::test]
    async fn a_cancelled_worker_cannot_free_a_slot_for_new_work_on_shutdown() {
        let (mut run, _) = campaign().prepare().unwrap();
        let mut tasks = JoinSet::<Result<Receipt>>::new();
        let worker = tasks.spawn(std::future::pending());
        let mut active = BTreeMap::from([(worker.id(), (3, Instant::now()))]);
        worker.abort();
        let joined = tasks.join_next_with_id().await.unwrap();
        assert!(finish_dispatch(&mut active, &mut run, &joined).is_err());
        assert!(active.contains_key(&worker.id()));
    }

    fn successful_collection() -> Receipt {
        Receipt {
            elapsed_ms: 5,
            process: airstrike_sandbox::Outcome {
                code: Some(0),
                stdout: "test_api.py::test_rename\n\n1 test collected in 0s".into(),
                ..Default::default()
            },
        }
    }

    #[tokio::test]
    async fn collection_completing_during_stop_never_starts_execution() {
        let (_root, ws) = sandbox();
        let c = campaign();
        let (_store, mut state) = Store::create(&c, &ws).unwrap();
        state.batches[0].active = Some(1);
        state.cancel_pending(Skipped, "Stop");
        assert_eq!(state.batches[0].phase, Phase::Collect);
        state.receive(&c, 0, successful_collection()).unwrap();
        assert_eq!(state.batches[0].phase, Phase::Execute);
        state.cancel_pending(Skipped, "Stop");
        assert_eq!(state.batches[0].phase, Phase::Done);
        assert_eq!(state.run.collected, 1);
        assert_eq!(state.run.results[0].outcome, Skipped);
        assert!(state.run.results[0].attempts.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn recovery_honors_a_stop_during_collection_but_resumes_a_shutdown() {
        use std::task::{Context, Poll, Waker};

        // Poll only the controller. The spawned worker never gets a turn.
        let mut context = Context::from_waker(Waker::noop());
        for request in [Control::Stop, Control::Suspend] {
            let (root, mut ws) = sandbox();
            ws.tests = root.path().join("tests");
            std::fs::create_dir(&ws.tests).unwrap();
            let c = campaign();
            let (tx, rx) = watch::channel(Control::Run);
            let (progress, mut updates) = mpsc::unbounded_channel();
            let mut task = Box::pin(execute(c.clone(), ws.clone(), Start::New, rx, progress));
            assert!(task.as_mut().poll(&mut context).is_pending());
            assert!(updates.try_recv().unwrap().active[0].contains("Collect"));
            tx.send_replace(request);
            assert!(task.as_mut().poll(&mut context).is_pending());
            drop(task);

            // The collector finished before cancellation. Its receipt reached
            // disk, but the controller died before saving the updated batch.
            let (_, batches) = c.prepare().unwrap();
            successful_collection()
                .persist(&ws, 1, &c, &batches[0])
                .unwrap();
            let (_tx, rx) = watch::channel(Control::Run);
            let (progress, mut updates) = mpsc::unbounded_channel();
            let mut recovery = Box::pin(execute(c, ws, Start::Recover, rx, progress));
            let result = recovery.as_mut().poll(&mut context);
            if request == Control::Stop {
                let Poll::Ready(Ok(run)) = result else {
                    panic!("a stopped collection must not dispatch execution");
                };
                assert_eq!(run.state, "stopped");
                assert_eq!(run.collected, 1);
                assert_eq!(run.results[0].outcome, Skipped);
                assert!(run.results[0].attempts.is_empty());
            } else {
                assert!(result.is_pending());
                assert!(updates.try_recv().unwrap().active[0].contains("Execute"));
            }
        }
    }

    #[tokio::test]
    async fn stop_prevents_dispatch_and_budget_gaps_are_explicit() {
        for (request, limit, outcome, status) in [
            (Control::Stop, 5, Skipped, "stopped"),
            (Control::Run, 0, Blocked, "interrupted"),
        ] {
            let (_root, ws) = sandbox();
            let mut c = campaign();
            c.limits.runner_secs = limit;
            let result = run(c.clone(), ws.clone(), Start::New, request).await;
            assert_eq!(result.state, status);
            assert_eq!(result.results[0].outcome, outcome);
            assert!(result.results[0].attempts.is_empty());
            assert!(!ws.output.join("invocation-1").exists());
            let (checkpoint, eligible) = c.read_retry_checkpoint(&ws).unwrap();
            assert_eq!(checkpoint, result);
            assert_eq!(eligible, limit > 0);
            assert_eq!(crate::read_checkpoint(&c, &ws).unwrap(), result);
        }
    }

    #[tokio::test]
    async fn suspending_returns_pending_work_for_explicit_recovery() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.targets[0].id = "unconfigured".into();
        let pending = run(c.clone(), ws.clone(), Start::New, Control::Suspend).await;
        assert_eq!(pending.state, "paused");
        assert!(!pending.terminal());
        assert!(!c.read_retry_checkpoint(&ws).unwrap().1);
        assert!(!ws.output.join("invocation-1").exists());
        let recovered = run(c, ws, Start::Recover, Control::Run).await;
        assert_eq!(recovered.state, "completed");
        assert!(recovered.results[0].reason.contains("No authorized route"));
    }

    #[tokio::test]
    async fn pause_and_resume_leave_work_pending_until_user_releases_it() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.targets[0].id = "unconfigured".into();
        let (sender, rx) = watch::channel(Control::Pause);
        let (progress, mut events) = mpsc::unbounded_channel();
        let task = tokio::spawn(execute(c, ws.clone(), Start::New, rx, progress));
        let paused = events.recv().await.unwrap();
        assert_eq!(paused.state, "paused");
        assert_eq!(paused.completed, 0);
        assert!(paused.active.is_empty());
        assert!(!task.is_finished());
        sender.send(Control::Run).unwrap();
        let result = task.await.unwrap().unwrap();
        assert_eq!(result.state, "completed");
        assert!(result.results[0].reason.contains("No authorized route"));
        assert!(!ws.output.join("invocation-1").exists());
    }

    #[tokio::test]
    async fn cycles_block_only_affected_profiles() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.targets[0].id = "unconfigured".into();
        for (i, id) in ["child", "independent"].into_iter().enumerate() {
            let mut profile = c.profiles[0].clone();
            profile.id = id.into();
            if i == 0 {
                profile.depends_on.push("api".into());
            }
            c.profiles.push(profile);
            let mut case = c.cases[0].clone();
            case.id = id.into();
            c.cases.push(case);
            let mut binding = c.bindings[0].clone();
            binding.case_id = id.into();
            binding.profile_id = id.into();
            c.bindings.push(binding);
            let mut selected = c.selected[0].clone();
            selected.case_id = id.into();
            c.selected.push(selected);
        }
        c.profiles[0].depends_on.push("child".into());
        let result = run(c, ws, Start::New, Control::Run).await;
        assert_eq!(
            result
                .results
                .iter()
                .filter(|r| r.reason.contains("Circular"))
                .count(),
            2
        );
        assert!(
            result
                .results
                .iter()
                .any(|r| r.reason.contains("No authorized route"))
        );
    }

    #[tokio::test]
    async fn recovery_uses_the_original_receipt_without_repeating_product_actions() {
        let (_root, ws) = sandbox();
        let c = campaign();
        let (store, mut state) = Store::create(&c, &ws).unwrap();
        state.batches[0].active = Some(1);
        state.batches[0].phase = Phase::Execute;
        state.batches[0].collected.insert(0);
        state.serial = 1;
        store.save(&state).unwrap();
        drop(store);
        let mut receipt = Receipt {
            elapsed_ms: 5,
            process: airstrike_sandbox::Outcome {
                code: Some(0),
                ..Default::default()
            },
        };
        receipt.process.files.insert(
            "junit.xml".into(),
            r#"<testsuite><testcase classname="test_api" name="test_rename"/></testsuite>"#.into(),
        );
        receipt.process.files.insert("events.jsonl".into(),r#"{"native_id":"test_api.py::test_rename","step_id":"request","check_id":"status","actual":403,"outcome":"passed"}"#.into());
        receipt.persist(&ws, 1, &c, &state.batches[0]).unwrap();
        let result = run(c.clone(), ws.clone(), Start::Recover, Control::Run).await;
        assert_eq!(result.results[0].outcome, Passed);
        assert_eq!(result.results[0].attempts.len(), 1);
        let second = run(c, ws.clone(), Start::Recover, Control::Run).await;
        assert_eq!(result, second);
        assert!(!ws.output.join("invocation-2").exists());
    }

    #[tokio::test]
    async fn a_manual_target_accepts_observations_and_blocks_native_work_in_the_same_run() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.targets[0].id = "operator".into();
        c.targets[0].runners.clear();
        let mut review = c.cases[0].clone();
        review.id = "review".into();
        review.implementation = "manual".into();
        review.steps[1].checks[0].manual_by = "reviewer".into();
        c.selected.push(crate::Selection {
            case_id: review.id.clone(),
            variant_id: "viewer".into(),
        });
        c.cases.push(review);
        let mut result = run(c.clone(), ws.clone(), Start::New, Control::Run).await;
        assert_eq!(result.results[0].outcome, Blocked);
        assert!(result.results[0].reason.contains("Runner is not allowed"));
        assert_eq!(result.results[1].outcome, Unverified);
        let observation = crate::ManualObservation {
            case_id: "review".into(),
            target: "operator".into(),
            ..crate::fixture::observation()
        };
        crate::observe(&c, &ws, &mut result, observation).unwrap();
        assert_eq!(result.results[0].outcome, Blocked);
        assert_eq!(result.results[1].outcome, Passed);
        assert_eq!(result.runner_ms, 0);
        assert!(!ws.output.join("invocation-1").exists());
    }

    #[tokio::test]
    async fn manual_retry_preserves_the_previous_observer_and_does_not_run_code() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.bindings.clear();
        c.cases[0].steps[1].checks[0].manual_by = "reviewer".into();
        let mut result = run(c.clone(), ws.clone(), Start::New, Control::Run).await;
        assert!(!c.read_retry_checkpoint(&ws).unwrap().1);
        let mut observation = crate::fixture::observation();
        observation.actual = serde_json::json!(200);
        crate::observe(&c, &ws, &mut result, observation).unwrap();
        assert!(c.read_retry_checkpoint(&ws).unwrap().1);
        let retry = run(c.clone(), ws.clone(), Start::Retry, Control::Run).await;
        let attempts = &retry.results[0].attempts;
        assert_eq!(attempts[0].outcome, Failed);
        assert_eq!(attempts[0], result.results[0].attempts[0]);
        assert_eq!(attempts[1].outcome, Unverified);
        assert!(attempts[1].checks[0].manual.is_none());
        assert!(!c.read_retry_checkpoint(&ws).unwrap().1);
        let waiting = run(c, ws.clone(), Start::Retry, Control::Run).await;
        assert_eq!(waiting.results, retry.results);
        assert!(!ws.output.join("invocation-1").exists());
    }

    #[test]
    fn a_pending_manual_check_only_holds_successful_native_work() {
        for (native, actual, required, retry) in [
            (None, None, true, true),
            (Some(Failed), None, false, true),
            (Some(Failed), Some(403), true, true),
            (Some(Passed), None, true, true),
            (Some(Passed), Some(200), true, true),
            (Some(Passed), Some(403), true, false),
        ] {
            let (_root, ws) = sandbox();
            let mut c = campaign();
            let checks = &mut c.cases[0].steps[1].checks;
            let mut review = checks[0].clone();
            review.id = "visual".into();
            review.manual_by = "operator".into();
            review.required = required;
            checks.push(review);
            let (_store, mut state) = Store::create(&c, &ws).unwrap();
            let mut process = airstrike_sandbox::Outcome {
                code: Some(if native == Some(Failed) { 1 } else { 0 }),
                ..Default::default()
            };
            if let Some(verdict) = native {
                let failure = if verdict == Failed { "<failure/>" } else { "" };
                process.files.insert("junit.xml".into(), format!(
                    r#"<testsuite><testcase classname="test_api" name="test_rename">{failure}</testcase></testsuite>"#
                ));
            }
            if let Some(value) = actual {
                process.files.insert(
                    "events.jsonl".into(),
                    serde_json::json!({
                        "native_id":"test_api.py::test_rename","step_id":"request",
                        "check_id":"status","actual":value,"outcome":"passed"
                    })
                    .to_string(),
                );
            }
            state.batches[0].active = Some(1);
            state.batches[0].phase = Phase::Execute;
            state
                .receive(
                    &c,
                    0,
                    Receipt {
                        process,
                        elapsed_ms: 1,
                    },
                )
                .unwrap();
            state.run.state = "completed".into();
            let first = state.run.results[0].clone();
            assert_eq!(first.attempts[0].native_outcome, native);
            assert!(first.attempts[0].checks[1].manual.is_none());
            assert_eq!(state.retry(&c).unwrap(), retry, "{first:#?}");
            assert_eq!(state.batches[0].phase == Phase::Collect, retry);
            assert_eq!(state.run.results[0], first);
        }
    }

    #[tokio::test]
    async fn uncertain_dispatch_holds_resources_and_is_ineligible_for_retry() {
        let (_root, ws) = sandbox();
        let mut c = campaign();
        c.profiles[0].resources.push("temp".into());
        c.targets[0].resources.push("temp".into());
        let (store, mut state) = Store::create(&c, &ws).unwrap();
        let resource = store.acquire(&mut state, "temp").unwrap();
        state.batches[0].active = Some(1);
        state.batches[0].phase = Phase::Execute;
        state.serial = 1;
        store.save(&state).unwrap();
        drop(store);
        let result = run(c.clone(), ws.clone(), Start::Recover, Control::Run).await;
        assert_eq!(result.state, "interrupted");
        assert_eq!(result.results[0].outcome, Unverified);
        assert!(resource.exists());
        assert!(!c.read_retry_checkpoint(&ws).unwrap().1);
        let retry = run(c, ws.clone(), Start::Retry, Control::Run).await;
        assert_eq!(retry.results, result.results);
        assert_eq!(retry.state, "interrupted");
        assert!(!ws.output.join("invocation-2").exists());
    }
}
