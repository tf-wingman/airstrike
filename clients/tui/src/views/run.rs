use super::*;
use crate::wire::LogScope;
use airstrike_sdk::{ReportFormat, verdict_light};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

fn elapsed(start: Option<DateTime<Utc>>, end: Option<DateTime<Utc>>) -> String {
    let Some(start) = start else {
        return "Waiting".into();
    };
    let duration = (end.unwrap_or_else(Utc::now) - start)
        .num_milliseconds()
        .max(0);
    if duration < 1000 {
        format!("{duration} ms")
    } else if duration < 60_000 {
        format!("{:.1} s", duration as f64 / 1000.)
    } else {
        format!("{}m {}s", duration / 60_000, (duration / 1000) % 60)
    }
}

pub(super) fn logs(run: Uuid, job: Option<Uuid>, attempt: Option<Uuid>) -> Cmd {
    Cmd::Go(Page::Logs(LogScope { run, job, attempt }))
}

fn assignment<'a>(run: &'a Run, job: &Job) -> Option<&'a Assignment> {
    run.plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key)
}

pub(super) fn state_tone(state: State) -> Tone {
    match state {
        State::Running | State::Stopping | State::Aborting => Tone::Live,
        State::Error | State::Blocked => Tone::Warn,
        _ => Tone::Muted,
    }
}

pub(super) fn judgment(label: impl std::fmt::Display, provisional: bool) -> String {
    if provisional {
        format!("Provisional AI · {label}")
    } else {
        label.to_string()
    }
}

pub(super) fn check_text(check: &CheckResult) -> String {
    format!(
        "{} · {}\n{}\nExpected  {}\nObserved  {}\n{}",
        judgment(&check.step, check.provisional),
        check.behavior,
        check.verdict,
        check.expected,
        check.actual,
        check.display_reason()
    )
}

fn observation_text(obs: &Observation, checks: &[&CheckResult]) -> String {
    let mut info = obs.observed_at.to_string();
    if let Some(code) = obs.exit_code {
        info.push_str(&format!("\nExit code  {code}"));
    }
    if let Some(status) = obs.http_status {
        info.push_str(&format!("\nHTTP  {status}"));
    }
    if !obs.message.is_empty() {
        info.push_str(&format!("\n{}", obs.message));
    }
    for check in checks {
        info.push_str(&format!("\n\n{}", check_text(check)));
    }
    for grade in &obs.grades {
        info.push_str(&format!(
            "\n\nJudge  {} · {}\nExpected behavior  {}\nModel  {}\nReasoning  {}\n{}",
            grade.agent,
            judgment(grade.verdict, grade.provisional),
            grade.behavior,
            grade.model,
            optional(&grade.effort, "Unspecified"),
            grade.reason
        ));
        for citation in &grade.citations {
            info.push_str(&format!("\nCitation  {citation}"));
        }
    }
    info.push_str(&format!(
        "\n\nStandard output\n{}\n\nStandard error\n{}",
        optional(&obs.stdout, "(empty)"),
        optional(&obs.stderr, "(empty)")
    ));
    if !obs.data.is_null() {
        info.push_str(&format!("\n\nData\n{}", json(&obs.data)));
    }
    info
}

fn controls_allowed(
    run: &Run,
    job: Option<&Job>,
    command: CommandKind,
) -> Result<(), &'static str> {
    let state = job.map_or(run.status, |j| j.status);
    let ready = matches!(run.status, State::Queued | State::Running);
    match command {
        CommandKind::Stop if !ready || !matches!(state, State::Queued | State::Running) => {
            Err("Only queued or running work can stop")
        }
        CommandKind::Start if job.is_none() => {
            Err("Start is for stopped jobs. Resume a stopped run")
        }
        CommandKind::Start | CommandKind::Resume if state != State::Stopped => {
            Err("Only stopped work can resume")
        }
        CommandKind::Start | CommandKind::Resume if job.is_some() && !ready => {
            Err("Resume the run first")
        }
        CommandKind::Abort if state.terminal() || state == State::Aborting => {
            Err("Work is already ending or complete")
        }
        CommandKind::Retry | CommandKind::Rerun if !state.terminal() => {
            Err("Wait for a final job or run state")
        }
        CommandKind::Retry | CommandKind::Rerun if !ready && !run.status.terminal() => {
            Err("Resume or finish the run first")
        }
        _ => Ok(()),
    }
}

impl Context<'_> {
    fn controls(&self, page: &mut Sheet, run: &Run, job: Option<&Job>) {
        let target = if job.is_some() { "job" } else { "run" };
        for (key, command) in [
            ('s', CommandKind::Start),
            ('o', CommandKind::Stop),
            ('u', CommandKind::Resume),
            ('x', CommandKind::Abort),
            ('y', CommandKind::Retry),
            ('Y', CommandKind::Rerun),
        ] {
            if command == CommandKind::Start && job.is_none() {
                continue;
            }
            let mut button = Button::new(
                key,
                format!("{command} {target}"),
                Cmd::Control(run.id, job.map(|j| j.id), command),
            );
            if let Err(reason) = controls_allowed(run, job, command) {
                button = button.require(false, reason);
            }
            if matches!(command, CommandKind::Retry | CommandKind::Rerun)
                && run.plan.revision != self.detail.target.revision
            {
                button = button.require(false, "Definition changed. Preview a new run");
            }
            page.actions.push(self.operator(button));
        }
    }

    pub fn run(&self, id: Uuid) -> Sheet {
        let mut page = Sheet::new(format!("Run {}", short(id)), "", "Loading jobs…");
        let Some(run) = self.store.run(id) else {
            return page;
        };
        let result = &run.assessment;
        page.title = format!(
            "Run {} · {} · {} {} · v{}",
            short(id),
            run.status,
            verdict_light(result.verdict).symbol(),
            judgment(result.verdict, result.checks.iter().any(|c| c.provisional)),
            run.revision
        );
        page.subtitle = format!(
            "{} · {} · {}",
            source_revision(&run.plan.source_revision),
            elapsed(run.started_at, run.finished_at),
            counts(&result.counts)
        );
        if let Some(slice) = scope::label(&run.plan) {
            page.subtitle = format!("{slice} · {}", page.subtitle);
        }
        page.action(
            'M',
            "Live matrix",
            Cmd::Go(Page::Matrix(Matrix::Frozen(id))),
        );
        page.action('L', "All logs", logs(id, None, None));
        if result
            .checks
            .iter()
            .any(|check| crate::review::eligible(run, check))
        {
            page.action('K', "Judge review", Cmd::Go(Page::Calibration(id)));
        }
        page.action('v', "Report", Cmd::Go(Page::Report(id, ReportFormat::Text)));
        page.action('p', "Frozen plan", Cmd::Go(Page::Plan(Some(id))));
        page.action('b', "Replay", Cmd::Go(Page::Replay(id)));
        if let Some(parent) = run.parent_run_id {
            page.action('P', "Parent run", Cmd::Go(Page::Run(parent)));
        }
        self.controls(&mut page, run, None);
        self.history_action(&mut page);
        // A live page is rebuilt on every event. Index once so a large
        // campaign doesn't scan the complete plan and assessment per job.
        let assignments = run
            .plan
            .assignments
            .iter()
            .map(|task| (task.key.as_str(), task))
            .collect::<HashMap<_, _>>();
        let mut by_assignment: HashMap<&str, Vec<&CheckResult>> = HashMap::new();
        for check in &result.checks {
            by_assignment
                .entry(&check.assignment_key)
                .or_default()
                .push(check);
        }
        for job in &run.jobs {
            let task = assignments.get(job.assignment_key.as_str()).copied();
            let case = task.map_or(job.assignment_key.as_str(), |a| a.case.as_str());
            let config = task.map(|a| labels(&a.config)).unwrap_or_default();
            let checks = by_assignment
                .get(job.assignment_key.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            let failed = checks.iter().any(|check| check.verdict == Verdict::Fail);
            let provisional = checks.iter().any(|check| check.provisional);
            let active = job.status == State::Running;
            let note = format!(
                "{} · {config}",
                if job.host.is_empty() {
                    "Unplaced"
                } else {
                    &job.host
                }
            );
            let mut info = format!(
                "{}\n\n{}\nJob  {}\nHost  {}\nBuild Host  {}\nElapsed  {}\nHeld  {}\nQuarantined  {}\n{} · {}",
                job.reason,
                config,
                job.id,
                optional(&job.host, "Unplaced"),
                optional(&job.build_host, "None"),
                elapsed(job.started_at, job.finished_at),
                job.held,
                job.quarantined,
                quantity(job.trials.len(), "trial"),
                quantity(checks.len(), "assertion")
            );
            for check in checks {
                info.push_str(&format!("\n\n{}", check_text(check)));
            }
            let mut row = Row::new(job.id, case, note)
                .detail(info)
                .badge(state_tone(job.status), judgment(job.status, provisional))
                .open("Job", Cmd::Go(Page::Job(id, job.id)))
                .action('l', "Job logs", logs(id, Some(job.id), None));
            if failed {
                row.lights.push((airstrike_sdk::Light::Red, active));
            }
            page.push(row);
        }
        page.push(
            Row::new("assessment", "Assessment and coverage", &result.evaluator)
                .detail(format!(
                    "{}{}\nRun  {}\nDigest  {}\n\nCoverage\n{}\n\nCounted obligations\n{}",
                    scope::description(&run.plan),
                    run.actor,
                    id,
                    result.digest,
                    json(&result.coverage),
                    json(&result.counts)
                ))
                .open("Read", Cmd::Inspect),
        );
        for successor in self
            .store
            .history
            .rows
            .iter()
            .filter(|s| s.parent_run_id == Some(id))
        {
            page.push(
                Row::new(successor.id, "Linked rerun", successor.id.to_string())
                    .open("Run", Cmd::Go(Page::Run(successor.id))),
            );
        }
        page
    }

    pub fn job(&self, id: Uuid, job_id: Uuid) -> Sheet {
        let mut page = Sheet::new(
            format!("Job {} · Run {}", short(job_id), short(id)),
            "",
            "Loading job…",
        );
        let Some(run) = self.store.run(id) else {
            return page;
        };
        let Some(job) = run.jobs.iter().find(|j| j.id == job_id) else {
            return page;
        };
        let checks = run
            .assessment
            .checks
            .iter()
            .filter(|c| c.assignment_key == job.assignment_key)
            .collect::<Vec<_>>();
        let provisional = checks.iter().any(|c| c.provisional);
        page.title = format!(
            "Job {} · {} · Run {} v{}",
            short(job_id),
            judgment(job.status, provisional),
            short(id),
            run.revision
        );
        let task = assignment(run, job);
        let case = task.and_then(|a| run.plan.definition.cases.iter().find(|c| c.key == a.case));
        page.subtitle = format!(
            "{} · {} · {}",
            task.map_or("", |a| a.case.as_str()),
            if job.host.is_empty() {
                "Unplaced"
            } else {
                &job.host
            },
            elapsed(job.started_at, job.finished_at)
        );
        if !job.reason.is_empty() {
            page.subtitle.push_str(&format!(" · {}", job.reason));
        }
        if let Some(slice) = scope::label(&run.plan) {
            page.subtitle = format!("{slice} · {}", page.subtitle);
        }
        page.action('l', "Job logs", logs(id, Some(job_id), None));
        if checks
            .iter()
            .any(|check| crate::review::eligible(run, check))
        {
            page.action('K', "Judge review", Cmd::Go(Page::Calibration(id)));
        }
        page.action('J', "Run", Cmd::Go(Page::Run(id)));
        page.action(
            'M',
            "Live matrix",
            Cmd::Go(Page::Matrix(Matrix::Frozen(id))),
        );
        self.controls(&mut page, run, Some(job));
        let mut info = format!(
            "{}\n\nJob  {}\nHost  {}\nBuild  {}\nHeld  {}\nQuarantine  {}\nElapsed  {}",
            job.reason,
            job_id,
            optional(&job.host, "Unplaced"),
            optional(&job.build_host, "None"),
            job.held,
            job.quarantined,
            elapsed(job.started_at, job.finished_at)
        );
        if let Some(assignment) = task {
            info.push_str(&format!("\n\nFrozen assignment\n{}", json(assignment)));
        }
        if let Some(case) = case {
            let current = self
                .detail
                .definition
                .cases
                .iter()
                .find(|c| c.key == case.key);
            info.push_str(&format!(
                "\n\nFrozen test case · r{}\n{}",
                run.plan.revision,
                json(case)
            ));
            match current {
                Some(now) if now != case => {
                    info.push_str(&format!("\n\nWorking test case changed\n{}", json(now)))
                }
                Some(_) => info.push_str("\n\nWorking test case matches this run."),
                None => info.push_str("\n\nThis test case has since been removed."),
            }
            if current.is_some() {
                page.action(
                    'd',
                    "Test case",
                    Cmd::Go(Page::Detail(Section::Cases, case.key.clone())),
                );
            }
        }
        for trial in &job.trials {
            for attempt in &trial.attempts {
                let title = format!("Trial {} · Attempt {}", trial.ordinal, attempt.ordinal);
                let mut text = format!(
                    "{}\nTrial  {}\nAttempt  {}\n{}\n\n",
                    attempt.reason, trial.id, attempt.id, attempt.started_at
                );
                for obs in &attempt.observations {
                    text.push_str(&format!(
                        "{} · {} · {} ms\n",
                        obs.step, obs.state, obs.duration_ms
                    ));
                }
                page.push(
                    Row::new(
                        attempt.id,
                        title,
                        elapsed(Some(attempt.started_at), attempt.finished_at),
                    )
                    .badge(
                        state_tone(attempt.status),
                        judgment(
                            attempt.status,
                            attempt
                                .observations
                                .iter()
                                .flat_map(|obs| &obs.grades)
                                .any(|grade| grade.provisional),
                        ),
                    )
                    .detail(text)
                    .open("Steps", Cmd::Go(Page::Attempt(id, job_id, attempt.id)))
                    .action(
                        'L',
                        "Attempt logs",
                        logs(id, Some(job_id), Some(attempt.id)),
                    ),
                );
            }
        }
        page.push(
            Row::new("assignment", "Placement and test case", job.reason.as_str())
                .detail(info)
                .open("Inspect", Cmd::Inspect),
        );
        for check in checks {
            let light = verdict_light(check.verdict);
            let mut row = Row::new(crate::review::check_id(check), &check.behavior, &check.step)
                .badge(
                    light.into(),
                    judgment(
                        format!("{} {}", light.symbol(), check.verdict),
                        check.provisional,
                    ),
                )
                .detail(check_text(check));
            if let Some(attempt) = check.attempt_id {
                row = row
                    .open("Step evidence", Cmd::Go(Page::Attempt(id, job_id, attempt)))
                    .action('L', "Attempt logs", logs(id, Some(job_id), Some(attempt)));
            }
            page.push(row);
        }
        page
    }

    pub fn attempt(&self, run_id: Uuid, job_id: Uuid, attempt_id: Uuid) -> Sheet {
        let mut page = Sheet::new(
            format!("Attempt {}", short(attempt_id)),
            "",
            "Waiting for step observations…",
        );
        let Some(run) = self.store.run(run_id) else {
            return page;
        };
        let Some(attempt) = run
            .jobs
            .iter()
            .find(|job| job.id == job_id)
            .into_iter()
            .flat_map(|job| &job.trials)
            .flat_map(|t| &t.attempts)
            .find(|a| a.id == attempt_id)
        else {
            return page;
        };
        page.subtitle = format!(
            "{} · {}",
            attempt.status,
            elapsed(Some(attempt.started_at), attempt.finished_at)
        );
        if !attempt.reason.is_empty() {
            page.subtitle.push_str(&format!(" · {}", attempt.reason));
        }
        page.action(
            'l',
            "Attempt logs",
            logs(run_id, Some(job_id), Some(attempt_id)),
        );
        let mut by_step: HashMap<&str, Vec<&CheckResult>> = HashMap::new();
        for check in run
            .assessment
            .checks
            .iter()
            .filter(|c| c.attempt_id == Some(attempt_id))
        {
            by_step.entry(&check.step).or_default().push(check);
        }
        for obs in &attempt.observations {
            let checks = by_step
                .get(obs.step.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            page.push(
                Row::new(&obs.step, &obs.step, format!("{} ms", obs.duration_ms))
                    .badge(
                        if obs.state == ObservationState::Completed {
                            Tone::Muted
                        } else {
                            Tone::Warn
                        },
                        judgment(obs.state, obs.grades.iter().any(|grade| grade.provisional)),
                    )
                    .detail(observation_text(obs, checks))
                    .open("Read", Cmd::Inspect),
            );
            for file in &obs.files {
                page.push(
                    Row::new(file.id, &file.name, &file.media_type)
                        .badge(Tone::Accent, format!("{} B", file.bytes))
                        .detail(json(file))
                        .open("Save artifact", Cmd::ExportArtifact(run_id, file.id)),
                );
            }
        }
        page
    }

    pub fn logs(&self, scope: LogScope) -> Sheet {
        let mut page = Sheet::new("Logs", "", "Waiting for recorded output…");
        let Some(feed) = self.store.logs.as_ref().filter(|f| f.scope == scope) else {
            return page;
        };
        let name = if let Some(attempt) = scope.attempt {
            format!("Attempt {}", short(attempt))
        } else if let Some(job) = scope.job {
            format!("Job {}", short(job))
        } else {
            format!("Run {}", short(scope.run))
        };
        page.title = format!(
            "Logs · {name} · {}",
            if feed.follow { "Following" } else { "Paused" }
        );
        page.subtitle = if feed.gap {
            "Gap in response cursor. Refresh to retry.".into()
        } else {
            format!(
                "Through #{} · / filter timestamp, source, level, step or message",
                feed.after
            )
        };
        page.action(
            'f',
            if feed.follow {
                "Pause follow"
            } else {
                "Follow"
            },
            Cmd::Follow,
        );
        page.actions.push(
            Button::new('p', "Earlier output", Cmd::Older)
                .require(feed.has_older(), "At the first loaded page"),
        );
        page.actions.push(
            Button::new('n', "Next output", Cmd::Newer)
                .require(feed.more, "No later page advertised"),
        );
        for log in &feed.rows {
            let tone = match log.level.as_str() {
                "error" | "fatal" => Tone::Fail,
                "warn" | "warning" => Tone::Warn,
                _ => Tone::Muted,
            };
            let note = format!(
                "{} · {} {}",
                log.observed_at.format("%T"),
                log.source,
                log.message
            );
            page.push(
                Row::new(
                    log.sequence,
                    format!("#{} {}", log.sequence, log.step_key),
                    "",
                )
                .excerpt(&note)
                .badge(tone, &log.level)
                .detail(format!(
                    "{} UTC · {}\nStep  {}\nSequence  {}\n\n{}",
                    log.observed_at.format("%F %T%.3f"),
                    log.source,
                    log.step_key,
                    log.sequence,
                    log.message
                ))
                .open("Read", Cmd::Inspect),
            );
        }
        page
    }

    pub fn report(&self, run: Uuid, format: ReportFormat) -> Sheet {
        let mut page = Sheet::new(
            format!("Results · Report · {}", short(run)),
            "Press i to scroll the complete report.",
            "Loading report…",
        );
        for (key, label, mode) in [
            ('v', "Text", ReportFormat::Text),
            ('J', "JSON", ReportFormat::Json),
            ('H', "HTML", ReportFormat::Html),
        ] {
            page.action(key, label, Cmd::Go(Page::Report(run, mode)));
        }
        if let Some((_, _, report)) = self
            .store
            .report
            .as_ref()
            .filter(|(id, mode, _)| *id == run && *mode == format)
        {
            let text = if format == ReportFormat::Json {
                serde_json::from_str::<serde_json::Value>(report)
                    .map(|doc| json(&doc))
                    .unwrap_or_else(|_| report.clone())
            } else {
                report.clone()
            };
            page.push(
                Row::new(
                    "report",
                    format!("{format:?}"),
                    format!("{} bytes", report.len()),
                )
                .detail(text)
                .open("Read", Cmd::Inspect),
            );
            page.action('w', "Export", Cmd::ExportReport(run, format));
        }
        page
    }

    pub fn replay(&self, id: Uuid) -> Sheet {
        let mut page = Sheet::new(
            format!("Results · Replay · {}", short(id)),
            "Re-evaluated from recorded evidence.",
            "Loading replay…",
        );
        let Some((_, result)) = self.store.replay.as_ref().filter(|(run, _)| *run == id) else {
            return page;
        };
        let status = self.store.run(id).map_or("No comparison", |run| {
            if run.assessment.digest == result.digest {
                "Matching digest"
            } else {
                "Digest changed"
            }
        });
        page.push(
            Row::new(
                "decision",
                status,
                judgment(
                    counts(&result.counts),
                    result.checks.iter().any(|c| c.provisional),
                ),
            )
            .detail(json(result))
            .open("Read", Cmd::Inspect),
        );
        for check in &result.checks {
            let light = verdict_light(check.verdict);
            page.push(
                Row::new(
                    format!("{}-{}", check.key, check.trial_id),
                    &check.behavior,
                    &check.step,
                )
                .badge(
                    light.into(),
                    judgment(
                        format!("{} {}", light.symbol(), check.verdict),
                        check.provisional,
                    ),
                )
                .detail(check_text(check))
                .open("Read", Cmd::Inspect),
            );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempt_evidence_shows_only_recorded_driver_fields_and_readable_grade_sources() {
        let mut obs = Observation {
            http_status: Some(201),
            grades: vec![Grade {
                agent: "reviewer".into(),
                model: "sample-model".into(),
                effort: "high".into(),
                behavior: "relevance".into(),
                citations: vec!["excerpt 1".into(), "excerpt 2".into()],
                reason: "Clear answer".into(),
                provisional: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = observation_text(&obs, &[]);
        for expected in [
            "HTTP  201",
            "Provisional AI",
            "Judge  reviewer",
            "Expected behavior  relevance",
            "Model  sample-model",
            "Reasoning  high",
            "Clear answer",
            "Citation  excerpt 1",
            "Citation  excerpt 2",
        ] {
            assert!(text.contains(expected));
        }
        assert!(!text.contains("Exit code"));
        obs.http_status = None;
        obs.exit_code = Some(0);
        let text = observation_text(&obs, &[]);
        assert!(text.contains("Exit code  0"));
        assert!(!text.contains("HTTP"));
    }

    #[test]
    fn job_rows_follow_server_order_and_show_only_matching_checks() {
        let session = Session::default();
        let detail = TargetDetail::default();
        let mut store = Store::default();
        store.set_detail(Box::new(detail.clone()));
        let mut run = Box::<Run>::default();
        let id = run.id;
        for key in ["first", "second"] {
            run.plan.assignments.push(Assignment {
                key: key.into(),
                case: format!("case-{key}"),
                ..Default::default()
            });
            run.jobs.insert(
                0,
                Job {
                    id: Uuid::new_v4(),
                    assignment_key: key.into(),
                    ..Default::default()
                },
            );
            run.assessment.checks.push(CheckResult {
                assignment_key: key.into(),
                actual: format!("output-{key}"),
                provisional: key == "second",
                verdict: if key == "first" {
                    Verdict::Fail
                } else {
                    Verdict::Pass
                },
                ..Default::default()
            });
        }
        let job = run.jobs[0].id;
        store.replay = Some((id, run.assessment.clone()));
        store.put_run(run);
        let context = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        let page = context.run(id);
        assert!(page.title.contains("Provisional AI"));
        assert!(page.rows[0].status.contains("Provisional AI"));
        assert!(!page.rows[1].status.contains("Provisional AI"));
        let job = context.job(id, job);
        assert!(job.title.contains("Provisional AI"));
        assert!(job.rows.last().unwrap().status.contains("Provisional AI"));
        assert!(context.replay(id).rows[2].status.contains("Provisional AI"));
        assert_eq!(page.rows[0].title, "case-second");
        assert!(page.rows[0].detail.contains("output-second"));
        assert!(!page.rows[0].detail.contains("output-first"));
        assert!(page.rows[0].lights.is_empty());
        assert_eq!(page.rows[1].title, "case-first");
        assert_eq!(page.rows[1].lights, [(airstrike_sdk::Light::Red, false)]);
    }

    #[test]
    fn control_scope_and_availability_follow_job_and_run_state() {
        let mut run = Run {
            status: State::Running,
            ..Run::default()
        };
        let mut job = Job {
            status: State::Stopped,
            ..Job::default()
        };
        assert!(controls_allowed(&run, Some(&job), CommandKind::Start).is_ok());
        assert!(controls_allowed(&run, None, CommandKind::Start).is_err());
        assert!(controls_allowed(&run, Some(&job), CommandKind::Stop).is_err());
        assert!(controls_allowed(&run, None, CommandKind::Stop).is_ok());
        run.status = State::Stopped;
        assert!(controls_allowed(&run, Some(&job), CommandKind::Resume).is_err());
        assert!(controls_allowed(&run, None, CommandKind::Resume).is_ok());
        job.status = State::Aborted;
        assert!(controls_allowed(&run, Some(&job), CommandKind::Abort).is_err());
        assert!(controls_allowed(&run, Some(&job), CommandKind::Retry).is_err());
        run.status = State::Finished;
        assert!(controls_allowed(&run, Some(&job), CommandKind::Retry).is_ok());
    }
}
