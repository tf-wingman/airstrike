//! Reconcile a completed invocation from live or recovered evidence. Native
//! selection never uses row position, even when a framework stops early.

use airstrike_runner::{Outcome::*, RunProfile, Runner};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

use crate::{
    Campaign, Outcome, RunResult,
    checkpoint::{State, Store},
    plan::{Batch, Phase},
    worker::Receipt,
};

impl State {
    pub fn receive(&mut self, campaign: &Campaign, index: usize, receipt: Receipt) -> Result<()> {
        let batch = &mut self.batches[index];
        let profile = &campaign.profiles[batch.profile];
        let target = &campaign.targets[batch.target].id;
        let serial = batch
            .active
            .take()
            .expect("a receipt must belong to an active invocation");
        let paths = receipt.paths(serial);
        let p = &receipt.process;
        let run = &mut self.run;
        run.runner_ms = run.runner_ms.saturating_add(receipt.elapsed_ms);
        let status = if p.timed_out {
            "timed out".into()
        } else if p.cancelled {
            "cancelled".into()
        } else if let Some(code) = p.code {
            format!("exit code {code}")
        } else {
            "no exit status".into()
        };
        let context = format!(
            "{} / {} / {:?} / {}",
            target, profile.id, batch.phase, status
        );
        run.event(
            target,
            None,
            0,
            "",
            format!("Controller received {context}"),
            &paths[0],
        );
        for path in &paths[1..] {
            run.event(target, None, 0, "", "Captured native evidence", path);
        }
        for issue in &p.issues {
            run.issues.push(format!("{context}. {issue}"));
        }
        if p.truncated {
            run.issues
                .push(format!("{context}. Output size limit reached."));
        }
        if let Some(reason) = &p.cleanup_error {
            run.issues
                .push(format!("{context}. Cleanup unconfirmed. {reason}"));
            batch.held = true;
            for id in &profile.resources {
                if let Some(lease) = self.leases.get_mut(id) {
                    lease.held = true;
                }
            }
        }
        if batch.phase == Phase::Collect {
            if !p.cancelled && !p.timed_out && !p.truncated && p.code == Some(0) && !batch.held {
                if let Err(error) = batch.collect(campaign, run, profile, &p.stdout) {
                    batch.finish(run, Blocked, &format!("Collection failed. {error}"));
                }
            } else {
                batch.finish(
                    run,
                    if p.cancelled { Skipped } else { Blocked },
                    &format!("Collection unavailable. {context}"),
                );
            }
            return Ok(());
        }

        let ids = batch.ids(campaign);
        let command = profile.execution(&ids)?;
        let read = |name: &String| p.files.get(name).map(String::as_str);
        let parsed = profile.parse(
            &ids,
            &p.stdout,
            command.report.as_ref().and_then(read),
            command.events.as_ref().and_then(read),
        );
        // A normal test failure can explain the runner's exit code without
        // affecting its siblings. A lost session cannot confirm their cleanup.
        let failure_code = match profile.runner {
            Runner::Cargo => 101,
            Runner::Pytest | Runner::Playwright => 1,
        };
        let explained_failure = p.code == Some(failure_code)
            && parsed
                .attempts
                .iter()
                .any(|n| n.outcome == Failed && n.attempt > 0 && n.attempt - 1 <= profile.retries);
        let abnormal = p.timed_out
            || p.cancelled
            || parsed.session_error
            || (p.code != Some(0) && !explained_failure);
        run.unknown.extend(parsed.unknown);
        run.issues.extend(
            parsed
                .issues
                .into_iter()
                .map(|issue| format!("{context}. {issue}")),
        );
        let mut missing = BTreeSet::new();
        let mut observations = Vec::new();
        let mut verdicts = Vec::new();
        let slots = profile.screenshots(&ids);
        for (position, member) in batch.remaining.iter().enumerate() {
            let binding = &campaign.bindings[member.binding];
            let case = &campaign.cases[member.case];
            let mut found = false;
            for native in parsed
                .attempts
                .iter()
                .filter(|n| n.native_id == binding.native_id)
            {
                if native.attempt == 0 || native.attempt - 1 > profile.retries {
                    run.unknown.push(format!(
                        "Unexpected attempt {} for {}",
                        native.attempt, native.native_id
                    ));
                    continue;
                }
                found = true;
                let row = &mut run.results[member.row];
                let offset = row.attempts.len();
                row.record(case, Some(binding), Some(native), &paths)?;
                let attempt = &mut row.attempts[offset];
                if !slots.is_empty() && native.outcome == Failed {
                    let image = format!("screenshot-{}-{}.png", position + 1, native.attempt);
                    if slots.contains(&image) && p.files.contains_key(&image) {
                        attempt
                            .evidence
                            .push(format!("invocation-{serial}/{image}"));
                    }
                }
                if let Some(label) = native.attachments.first() {
                    run.issues.push(format!(
                        "{context}. {} attempt {}. {} reporter attachment(s) unavailable. First label {label}.",
                        binding.native_id, attempt.attempt, native.attachments.len(),
                    ));
                }
                if p.cleanup_error.is_some() || (abnormal && native.started) {
                    attempt.missing_cleanup();
                }
                if !attempt.pending_cleanup_checks
                    && attempt.cleanup.is_some_and(|outcome| outcome != Passed)
                {
                    batch.held = true;
                }
                for id in &profile.resources {
                    if let Some(lease) = self.leases.get_mut(id) {
                        lease.users.push((member.row, offset));
                    }
                }
                let number = attempt.attempt;
                let outcome = attempt.outcome;
                row.refresh();
                for event in &native.observations {
                    if !binding.check_ids.contains(&event.check_id)
                        || !case.steps.iter().any(|s| {
                            s.id == event.step_id && s.checks.iter().any(|c| c.id == event.check_id)
                        })
                    {
                        run.unknown.push(format!(
                            "{} / {} / {}",
                            binding.native_id, event.step_id, event.check_id
                        ));
                        continue;
                    }
                    observations.push((member.row, number, event));
                }
                verdicts.push((member.row, number, outcome));
            }
            if !found {
                let row = &mut run.results[member.row];
                row.record(case, Some(binding), None, &paths)?;
                let attempt = row.attempts.last_mut().unwrap();
                attempt.reason = format!("Native start and verdict unknown. {status}");
                if p.cleanup_error.is_some() {
                    attempt.missing_cleanup();
                }
                row.refresh();
                missing.insert(&binding.native_id);
            }
        }
        // Native results are joined by identity. The original JSONL line
        // orders observations across tests, even when their IDs interleave.
        observations.sort_unstable_by_key(|(_, _, event)| event.line);
        let log = format!("invocation-{serial}/events.jsonl");
        for (row, number, event) in observations {
            run.event(
                target,
                Some(row),
                number,
                &event.step_id,
                format!(
                    "Controller parsed observation {} at line {}",
                    event.check_id, event.line
                ),
                &log,
            );
        }
        for (row, number, outcome) in verdicts {
            run.event(
                target,
                Some(row),
                number,
                "",
                format!("Controller recorded {outcome:?}"),
                &paths[0],
            );
        }
        if !missing.is_empty() {
            run.issues.push(format!(
                "{context}. No native result for {} selected tests.",
                missing.len()
            ));
        }
        if abnormal {
            run.issues.push(format!(
                "{context}. Runner ended abnormally. Session cleanup is unverified."
            ));
        }
        batch.remaining.clear();
        batch.phase = Phase::Done;
        Ok(())
    }

    /// Do not guess what ran after an interrupted dispatch or reuse its lease.
    pub fn uncertain(&mut self, campaign: &Campaign, index: usize) {
        let batch = &mut self.batches[index];
        let profile = &campaign.profiles[batch.profile];
        let message = format!(
            "{} / {}. Worker interrupted. Progress and cleanup unknown.",
            campaign.targets[batch.target].id, profile.id
        );
        batch.held = true;
        for id in &profile.resources {
            if let Some(lease) = self.leases.get_mut(id) {
                lease.held = true;
            }
        }
        let outcome = if batch.phase == Phase::Collect {
            Blocked
        } else {
            Unverified
        };
        batch.finish(&mut self.run, outcome, &message);
        self.run.issues.push(message);
    }

    /// Release a scratch directory after its last consumer, including after a
    /// cancellation. A changed or uncertain owner leaves the directory intact.
    pub fn release_unused(&mut self, campaign: &Campaign, store: &Store) {
        let ids: Vec<_> = self.leases.keys().cloned().collect();
        for id in ids {
            let lease = &self.leases[&id];
            if self.batches.iter().any(|b| {
                b.phase != Phase::Done && campaign.profiles[b.profile].resources.contains(&id)
            }) {
                continue;
            }
            let released = store.release(&id, lease);
            for &(row, offset) in &lease.users {
                let Some(variant) = self.run.results.get_mut(row) else {
                    continue;
                };
                if let Some(attempt) = variant.attempts.get_mut(offset) {
                    if released.is_err() {
                        attempt.missing_cleanup();
                    } else {
                        attempt.cleanup.get_or_insert(Passed);
                    }
                }
                variant.refresh();
            }
            if let Err(error) = released {
                let message = format!("Resource {id} cleanup unconfirmed. {error}");
                if !self.run.issues.contains(&message) {
                    self.run.event("executor", None, 0, "", &message, "");
                    self.run.issues.push(message);
                }
                self.leases.get_mut(&id).unwrap().held = true;
            } else {
                self.leases.remove(&id);
                self.run.event(
                    "executor",
                    None,
                    0,
                    "",
                    format!("Released resource {id}"),
                    "",
                );
            }
        }
    }
}

impl crate::AttemptResult {
    fn missing_cleanup(&mut self) {
        self.pending_cleanup_checks = false;
        if self.cleanup != Some(Outcome::Failed) {
            self.cleanup = Some(Incomplete);
        }
        if self.outcome == Passed {
            self.outcome = Incomplete;
            self.reason = "Required cleanup is unconfirmed".into();
        }
    }
}

impl Batch {
    fn collect(
        &mut self,
        campaign: &Campaign,
        run: &mut RunResult,
        profile: &RunProfile,
        stdout: &str,
    ) -> Result<()> {
        let discovered: BTreeSet<_> = profile.discover(stdout)?.into_iter().collect();
        run.discovered += discovered.len().saturating_sub(self.discovered);
        self.discovered = self.discovered.max(discovered.len());
        self.remaining.retain(|m| {
            let row = &mut run.results[m.row];
            if !discovered.contains(&campaign.bindings[m.binding].native_id) {
                if row.outcome != Failed {
                    row.outcome = Blocked;
                    row.reason = "Native ID not collected".into();
                }
                return false;
            }
            if self.collected.insert(m.row) {
                run.collected += 1;
            }
            true
        });
        ensure!(!self.remaining.is_empty(), "No selected native IDs");
        self.phase = Phase::Execute;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Workspace, fixture::campaign};
    use std::path::PathBuf;

    fn receipt(stdout: &str) -> Receipt {
        Receipt {
            elapsed_ms: 5,
            process: airstrike_sandbox::Outcome {
                stdout: stdout.into(),
                code: Some(0),
                ..Default::default()
            },
        }
    }

    fn two_tests(runner: Runner, prefix: &str) -> Campaign {
        let mut c = campaign();
        c.profiles[0].runner = runner;
        let variant = c.cases[0].variants.pop().unwrap();
        let selected = c.selected.pop().unwrap();
        let binding = c.bindings.pop().unwrap();
        for id in ["a", "b"] {
            let mut row = variant.clone();
            row.id = id.into();
            c.cases[0].variants.push(row);
            let mut choice = selected.clone();
            choice.variant_id = id.into();
            c.selected.push(choice);
            let mut native = binding.clone();
            native.variant_id = id.into();
            native.native_id = format!("{prefix}{id}");
            c.bindings.push(native);
        }
        c
    }

    #[test]
    fn playwright_global_error_cannot_be_explained_by_a_failed_sibling() {
        use serde_json::json;

        let c = two_tests(Runner::Playwright, "api.spec.js › ");
        for (errors, outcome, cleanup) in [
            (json!([]), Passed, None),
            (
                json!([{"message":"global teardown failed"}]),
                Incomplete,
                Some(Incomplete),
            ),
        ] {
            let root = tempfile::tempdir().unwrap();
            let ws = Workspace::new(PathBuf::new(), None, root.path().into());
            let (_store, mut state) = Store::create(&c, &ws).unwrap();
            state.batches[0].active = Some(2);
            state.batches[0].phase = Phase::Execute;
            let report = json!({"errors":errors,"suites":[{"title":"api.spec.js","specs":[
                {"file":"api.spec.js","title":"a","tests":[{"projectName":"",
                    "results":[{"status":"failed","retry":0}]}]},
                {"file":"api.spec.js","title":"b","tests":[{"projectName":"",
                    "results":[{"status":"passed","retry":0}]}]}
            ]}]});
            let mut r = receipt(&report.to_string());
            r.process.code = Some(1);
            r.process.files.insert(
                "events.jsonl".into(),
                json!({
                    "native_id":"api.spec.js › b","step_id":"request","check_id":"status",
                    "actual":403,"outcome":"passed"
                })
                .to_string(),
            );
            state.receive(&c, 0, r).unwrap();
            let rows = &state.run.results;
            assert_eq!(rows[0].outcome, Failed);
            assert_eq!(rows[1].attempts[0].native_outcome, Some(Passed));
            assert_eq!(rows[1].outcome, outcome);
            assert!(rows.iter().all(|row| row.attempts[0].cleanup == cleanup));
            assert_eq!(state.batches[0].held, cleanup.is_some());
        }
    }

    #[test]
    fn controller_records_b_before_a_when_the_native_log_does() {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(PathBuf::new(), None, root.path().into());
        let c = two_tests(Runner::Pytest, "test_api.py::test_");
        let (_store, mut state) = Store::create(&c, &ws).unwrap();
        state.batches[0].active = Some(2);
        state.batches[0].phase = Phase::Execute;
        let mut r = receipt("");
        r.process.files.insert(
            "junit.xml".into(),
            r#"<testsuite>
            <testcase classname="test_api" name="test_a"/>
            <testcase classname="test_api" name="test_b"/>
        </testsuite>"#
                .into(),
        );
        r.process.files.insert("events.jsonl".into(), concat!(
            r#"{"native_id":"test_api.py::test_b","started":true}"#, "\n",
            r#"{"native_id":"test_api.py::test_b","step_id":"request","check_id":"status","actual":403,"outcome":"passed"}"#, "\n",
            r#"{"native_id":"test_api.py::test_a","step_id":"request","check_id":"status","actual":200,"outcome":"passed"}"#
        ).into());
        state.receive(&c, 0, r).unwrap();
        assert_eq!(state.run.results[0].variant_id, "a");
        assert_eq!(state.run.results[0].outcome, Failed);
        assert_eq!(state.run.results[1].outcome, Passed);
        let events: Vec<_> = state
            .run
            .events
            .iter()
            .filter(|event| event.step_id == "request")
            .collect();
        assert_eq!(events.len(), 2);
        for (event, variant, line) in [(events[0], "b", 2), (events[1], "a", 3)] {
            assert_eq!(event.variant_id, variant);
            assert_eq!(event.attempt, 1);
            assert_eq!(event.evidence, "invocation-2/events.jsonl");
            assert_eq!(
                event.event,
                format!("Controller parsed observation status at line {line}")
            );
        }
        assert!(events[0].sequence < events[1].sequence);
    }

    #[test]
    fn collection_keeps_unselected_native_tests_out_of_execution() {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(PathBuf::new(), None, root.path().into());
        let c = campaign();
        let (_store, mut state) = Store::create(&c, &ws).unwrap();
        state.batches[0].active = Some(1);
        state
            .receive(
                &c,
                0,
                receipt("test_api.py::test_other\n\n1 test collected in 0s"),
            )
            .unwrap();
        assert_eq!(state.batches[0].phase, Phase::Done);
        assert_eq!(state.run.results[0].outcome, Blocked);
        assert_eq!(state.run.discovered, 1);
        assert_eq!(state.run.collected, 0);
    }

    #[test]
    fn scratch_release_does_not_confirm_case_cleanup_or_lift_a_review_hold() {
        let mut c = campaign();
        c.targets[0].resources.push("temp".into());
        c.profiles[0].resources.push("temp".into());
        c.profiles.push(RunProfile {
            id: "later".into(),
            ..c.profiles[0].clone()
        });
        let later = Batch::new(0, 1);
        let mut cleanup = c.cases[0].steps[1].clone();
        cleanup.id = "restore".into();
        cleanup.cleanup = true;
        cleanup.checks[0].id = "review".into();
        cleanup.checks[0].manual_by = "operator".into();
        c.cases[0].steps.push(cleanup);
        for interrupted in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let ws = Workspace::new(PathBuf::new(), None, root.path().into());
            let (store, mut state) = Store::create(&c, &ws).unwrap();
            let scratch = store.acquire(&mut state, "temp").unwrap();
            state.batches[0].active = Some(1);
            state.batches[0].phase = Phase::Execute;
            let mut r = receipt("");
            r.process.timed_out = interrupted;
            r.process.files.insert(
                "junit.xml".into(),
                r#"<testsuite><testcase classname="test_api" name="test_rename"/></testsuite>"#
                    .into(),
            );
            state.receive(&c, 0, r).unwrap();
            state.release_unused(&c, &store);
            assert!(!scratch.exists());
            let attempt = &state.run.results[0].attempts[0];
            assert_eq!(
                attempt.cleanup,
                Some(if interrupted { Incomplete } else { Unverified })
            );
            assert!(later.ready(&c, &state.batches, &state.run).is_err());

            state.run.state = "completed".into();
            store.save(&state).unwrap();
            drop(store);
            let mut review = crate::fixture::observation();
            review.check_id = "review".into();
            crate::observe(&c, &ws, &mut state.run, review).unwrap();
            let (run, retry) = c.read_retry_checkpoint(&ws).unwrap();
            assert_eq!(retry, !interrupted);
            assert_eq!(later.ready(&c, &state.batches, &run).is_ok(), !interrupted);
        }
    }

    #[test]
    fn missing_cleanup_or_loss_of_a_shared_mount_cannot_pass() {
        let root = tempfile::tempdir().unwrap();
        let ws = Workspace::new(PathBuf::new(), None, root.path().into());
        let mut c = campaign();
        c.profiles[0].resources.push("temp".into());
        c.targets[0].resources.push("temp".into());
        let (store, mut state) = Store::create(&c, &ws).unwrap();
        let dir = store.acquire(&mut state, "temp").unwrap();
        state.batches[0].active = Some(1);
        state
            .receive(
                &c,
                0,
                receipt("test_api.py::test_rename\n\n1 test collected in 0s"),
            )
            .unwrap();
        assert_eq!(state.batches[0].phase, Phase::Execute);
        state.release_unused(&c, &store);
        assert!(dir.exists());
        state.batches[0].active = Some(2);
        let mut r = receipt("");
        r.process.files.insert(
            "junit.xml".into(),
            r#"<testsuite><testcase classname="test_api" name="test_rename"/></testsuite>"#.into(),
        );
        r.process.files.insert("events.jsonl".into(),r#"{"native_id":"test_api.py::test_rename","step_id":"request","check_id":"status","actual":403,"outcome":"passed"}"#.into());
        state.receive(&c, 0, r).unwrap();
        assert_eq!(state.run.results[0].outcome, Passed);
        std::fs::rename(&dir, root.path().join("moved")).unwrap();
        std::fs::create_dir(&dir).unwrap();
        state.release_unused(&c, &store);
        assert!(dir.exists());
        assert_eq!(state.run.results[0].outcome, Incomplete);
        assert_eq!(state.run.results[0].attempts[0].cleanup, Some(Incomplete));
    }
}
