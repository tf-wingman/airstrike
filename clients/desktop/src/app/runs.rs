use super::{
    plan::{configuration, plan_details, slice_identity, slice_label},
    widgets::*,
    *,
};
use chrono::{DateTime, Utc};

#[derive(Default)]
pub(super) struct Execution {
    pub selected: Option<Uuid>,
    pub run: Option<Arc<Run>>,
    pub job: Option<Uuid>,
    pub confirm: Option<(Uuid, Control)>,
    search: String,
    unfinished: bool,
}

pub(super) fn command_denial(
    run: State,
    job: Option<State>,
    command: CommandKind,
    stale_plan: bool,
) -> Option<&'static str> {
    use CommandKind::*;
    let state = job.unwrap_or(run);
    let ready = matches!(run, State::Running | State::Queued);
    match command {
        Start if job.is_none() => Some("Use Start run to launch a new plan."),
        Start | Resume if state != State::Stopped => Some("Only stopped work can resume."),
        Start | Resume if job.is_some() && !ready => Some("Resume the whole run first."),
        Stop if !ready || !matches!(state, State::Running | State::Queued) => {
            Some("Only queued or running work can stop.")
        }
        Abort if state.terminal() || state == State::Aborting => {
            Some("Work has ended or is already aborting.")
        }
        Retry | Rerun if !state.terminal() => Some("Wait for the selected work to finish."),
        Retry | Rerun if !ready && !run.terminal() => Some("Resume or finish the run first."),
        Retry | Rerun if stale_plan => Some("The Target changed. Preview a new run."),
        _ => None,
    }
}

pub(super) fn elapsed(start: Option<DateTime<Utc>>, end: Option<DateTime<Utc>>) -> String {
    let Some(start) = start else {
        return "No start recorded".to_owned();
    };
    let ms = (end.unwrap_or_else(Utc::now) - start)
        .num_milliseconds()
        .max(0);
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{}s", ms / 1000)
    } else {
        format!("{}m {}s", ms / 60_000, (ms / 1_000) % 60)
    }
}

impl Session {
    pub(super) fn list_runs(&mut self, unfinished: bool) {
        self.net.cancel(Slot::Run);
        self.clear_judge_review();
        self.work.execution = Execution {
            unfinished,
            ..Default::default()
        };
        self.navigate(Page::Runs);
    }

    pub(super) fn ensure_run(&mut self) {
        if self.work.execution.selected.is_none() {
            self.work.execution.selected = self.work.history.rows.first().map(|r| r.id);
        }
        if self.work.execution.run.is_none() && !self.net.busy(Slot::Run) {
            self.load_run();
        }
    }

    pub(super) fn run_picker(&mut self, ui: &mut Ui) {
        if self.work.history.rows.is_empty() && self.work.execution.run.is_none() {
            ui.weak("No runs are available yet.");
            return;
        }
        self.history_controls(ui);
        let mut selected = self.work.execution.selected;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_label("Run")
                .selected_text(selected.map_or("Choose a run".into(), short))
                .width(300.)
                .show_ui(ui, |ui| {
                    for run in self.work.history.rows.iter() {
                        ui.selectable_value(
                            &mut selected,
                            Some(run.id),
                            format!(
                                "{}   {}   {}   {}",
                                short(run.id),
                                self.work.history.status(run),
                                run.created_at.format("%d %b %H:%M UTC"),
                                slice_identity(&run.scope).unwrap_or_default()
                            ),
                        );
                    }
                });
            if selected != self.work.execution.selected {
                self.clear_judge_review();
                self.work.execution.selected = selected;
                self.work.execution.job = None;
                self.work.execution.run = None;
                self.load_run();
            }
            if self.net.busy(Slot::Run) {
                ui.spinner();
            } else if ui.button("Reload run").clicked() {
                self.load_run();
            }
        });
        if let Some(run) = &self.work.execution.run {
            slice_label(ui, &run.plan);
        }
    }

    pub(super) fn open_run(&mut self, id: Uuid, job: Option<Uuid>) {
        self.navigate(Page::Runs);
        if self.work.execution.selected != Some(id) {
            self.clear_judge_review();
        }
        let view = &mut self.work.execution;
        if view.selected != Some(id) {
            view.run = None;
        }
        view.selected = Some(id);
        view.job = job;
        self.load_run();
    }

    pub(super) fn load_run(&mut self) {
        let (Some(target), Some(id)) = (self.selected, self.work.execution.selected) else {
            return;
        };
        self.net.read(
            Slot::Run,
            move |api| async move { api.run(target, id).await },
            |app, result| {
                let view = &mut app.work.execution;
                if app.selected == Some(result.target_id) && view.selected == Some(result.id) {
                    app.work
                        .history
                        .record(result.target_id, RunSummary::from(&result));
                    view.run = Some(Arc::new(result));
                }
            },
        );
    }

    pub(super) fn accept_run(&mut self, run: Run, job: Option<Uuid>) {
        if self.selected != Some(run.target_id) {
            return;
        }
        self.net.cancel(Slot::Run);
        self.clear_judge_review();
        self.navigate(Page::Runs);
        let view = &mut self.work.execution;
        let id = run.id;
        view.job = job.filter(|id| run.jobs.iter().any(|j| j.id == *id));
        view.selected = Some(id);
        self.work
            .history
            .record(run.target_id, RunSummary::from(&run));
        view.run = Some(Arc::new(run));
        self.notice = Some(format!("Run {} acknowledged.", short(id)));
        self.refresh();
    }

    pub(super) fn run_list(&mut self, ui: &mut Ui, records: &[&RunSummary]) {
        if records.is_empty() {
            ui.weak("No matches in the loaded run history.");
        }
        for run in records {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .link(RichText::new(short(run.id)).monospace())
                    .on_hover_text(run.id.to_string())
                    .clicked()
                {
                    self.open_run(run.id, None);
                }
                ui.label(self.work.history.status(run));
                if !run.status.terminal() && !self.work.history.open(run.id) {
                    return;
                }
                let signal = airstrike_sdk::light(&run.counts, run.status == State::Running);
                light(ui, self.theme, signal, signal.label());
                count_label(ui, &run.counts);
                ui.weak(format!(
                    "{} / {}",
                    run.finished_jobs,
                    quantity(run.job_count as usize, "job")
                ));
            });
            ui.horizontal_wrapped(|ui| {
                ui.weak(run.created_at.format("%Y-%m-%d %H:%M UTC").to_string());
                if !run.source_revision.is_empty() {
                    ui.label(&run.source_revision);
                }
                if !run.scope.campaign.is_empty() {
                    ui.weak(format!("Campaign    {}", run.scope.campaign));
                }
                if let Some(identity) = slice_identity(&run.scope) {
                    ui.weak(identity);
                }
                if !run.hosts.is_empty() {
                    ui.weak(format!("Hosts    {}", run.hosts.join(", ")));
                }
            });
            ui.separator();
        }
    }

    pub(super) fn runs(&mut self, ui: &mut Ui, current: &TargetDetail) {
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Runs.title());
            if ui
                .button(Page::Plan.title())
                .on_hover_text("Open the run planner with your current selections.")
                .clicked()
            {
                self.route(Page::Plan);
            }
            if action(ui, "Start run", self.denial(false)) {
                self.plan(LaunchScope::default());
            }
            if self.work.execution.selected.is_some() && ui.button("All runs").clicked() {
                self.list_runs(false);
            }
        });
        if self.work.execution.selected.is_none() {
            self.history_controls(ui);
            ui.horizontal_wrapped(|ui| {
                let input = ui
                    .add(
                        TextEdit::singleline(&mut self.work.execution.search)
                            .hint_text("Filter loaded runs or paste a full run UUID")
                            .desired_width(340.),
                    )
                    .on_hover_text("Filter by run, Host, test case, campaign, slice or revision.");
                let id = self.work.execution.search.trim().parse::<Uuid>().ok();
                let launch = action(
                    ui,
                    "Open by ID",
                    id.is_none().then_some("Enter a run UUID from this Target."),
                );
                if let Some(id) = id
                    && (launch
                        || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.open_run(id, None);
                }
                ui.checkbox(
                    &mut self.work.execution.unfinished,
                    format!("Unfinished ({})", self.work.history.open_count()),
                );
            });
            let q = self.work.execution.search.trim().to_lowercase();
            let runs = self.work.history.rows.clone();
            let shown: Vec<_> = runs
                .iter()
                .filter(|r| !self.work.execution.unfinished || self.work.history.open(r.id))
                .filter(|r| {
                    q.is_empty()
                        || format!(
                            "{} {} {} {} {} {} {}",
                            r.id,
                            self.work.history.status(r),
                            r.hosts.join(" "),
                            r.cases.join(" "),
                            r.scope.campaign,
                            slice_identity(&r.scope).unwrap_or_default(),
                            r.source_revision
                        )
                        .to_lowercase()
                        .contains(&q)
                })
                .collect();
            self.run_list(ui, &shown);
            return;
        }
        let Some(run) = self.work.execution.run.clone() else {
            if self.net.busy(Slot::Run) {
                ui.spinner();
            } else if ui.button("Retry loading run").clicked() {
                self.load_run()
            }
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.monospace(run.id.to_string());
            ui.strong(run.status.to_string());
            ui.weak(details([
                run.actor.as_str(),
                &run.plan.source_revision,
                &elapsed(run.started_at, run.finished_at),
            ]));
            if let Some(parent) = run.parent_run_id
                && ui.link(format!("Parent {}", short(parent))).clicked()
            {
                self.open_run(parent, None);
            }
        });
        ui.horizontal_wrapped(|ui| {
            assessment_summary(ui, self.theme, &run.assessment);
        });
        slice_label(ui, &run.plan);
        self.controls(ui, current, &run, None);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Results").clicked() {
                self.navigate(Page::Results);
            }
            if ui.button(Page::Matrix.title()).clicked() {
                self.frozen_matrix();
            }
            if ui.button("Run logs").clicked() {
                self.follow(run.id, None, None, String::new());
            }
            if run.plan.scope.slice.is_some() && ui.button("Plan another slice")
                .on_hover_text("Copy the filters into the current Target revision. Preview the new selection before launching.")
                .clicked() {
                self.edit_scope(run.plan.scope.clone());
            }
        });
        self.logs(ui, &run);
        ui.collapsing(
            format!("Frozen plan   ·   Revision {}", run.plan.revision),
            |ui| plan_details(ui, &run.plan),
        );
        section(ui, format!("Jobs   {}", run.jobs.len()));
        for job in &run.jobs {
            let assignment = run
                .plan
                .assignments
                .iter()
                .find(|a| a.key == job.assignment_key);
            ui.push_id(job.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let active = self.work.execution.job == Some(job.id);
                    let name = assignment.map_or(job.assignment_key.as_str(), |a| a.case.as_str());
                    if ui
                        .selectable_label(active, format!("{}   {}", short(job.id), name))
                        .clicked()
                    {
                        self.work.execution.job = (!active).then_some(job.id);
                        self.work.execution.confirm = None;
                    }
                    ui.label(job.status.to_string());
                    if let Some(a) = assignment {
                        ui.weak(configuration(&a.config));
                    }
                    ui.label(if job.host.is_empty() {
                        "Awaiting placement".to_string()
                    } else {
                        format!("Host  {}", job.host)
                    });
                    if !job.build_host.is_empty() {
                        ui.weak(format!("Build  {}", job.build_host));
                    }
                    ui.weak(elapsed(job.started_at, job.finished_at));
                });
                if !job.reason.is_empty() {
                    ui.label(display_text(&job.reason));
                }
                if job.quarantined {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Quarantined. Review the linked incident before releasing resources.",
                    );
                }
                if self.work.execution.job == Some(job.id) {
                    self.controls(ui, current, &run, Some(job));
                    if let Some(a) = assignment {
                        if let Some(case) =
                            run.plan.definition.cases.iter().find(|c| c.key == a.case)
                        {
                            ui.collapsing("Frozen test case definition", |ui| json(ui, case));
                        }
                        if let Some(latest) = job.trials.last().and_then(|t| t.attempts.last()) {
                            let last = latest
                                .observations
                                .last()
                                .map_or("No recorded step", |o| o.step.as_str());
                            ui.weak(format!(
                                "Attempt {}   •   Last observation   {last}",
                                latest.ordinal
                            ));
                        }
                    }
                    self.attempts(ui, &run, job);
                    ui.collapsing("Execution record", |ui| json(ui, job));
                }
                ui.separator();
            });
        }
    }

    fn controls(&mut self, ui: &mut Ui, current: &TargetDetail, run: &Run, job: Option<&Job>) {
        let id = run.id;
        let target = run.target_id;
        let job_id = job.map(|j| j.id);
        let subject = job.map_or_else(
            || "Whole run".to_owned(),
            |j| format!("Job {}", short(j.id)),
        );
        ui.horizontal_wrapped(|ui| {
            ui.strong(&subject);
            for &command in CommandKind::ALL {
                if command == CommandKind::Start && job.is_none() {
                    continue;
                }
                let disabled = self.denial(false).or_else(|| {
                    command_denial(
                        run.status,
                        job.map(|j| j.status),
                        command,
                        run.plan.revision != current.target.revision,
                    )
                });
                let label = match command {
                    CommandKind::Start => "Start",
                    CommandKind::Stop => "Stop",
                    CommandKind::Resume => "Resume",
                    CommandKind::Abort => "Abort",
                    CommandKind::Retry => "Retry",
                    CommandKind::Rerun => "Rerun",
                };
                if action(ui, label, disabled) {
                    let body = Control {
                        revision: run.revision,
                        job_id,
                        command,
                    };
                    if matches!(
                        command,
                        CommandKind::Abort | CommandKind::Retry | CommandKind::Rerun
                    ) {
                        self.work.execution.confirm = Some((id, body));
                    } else {
                        self.control(target, id, body);
                    }
                }
            }
        });
        if let Some((source, control)) = self.work.execution.confirm.clone()
            && source == id
            && control.job_id == job_id
        {
            let explanation = match control.command {
                CommandKind::Abort => {
                    "Ends the selected work and starts cleanup. It cannot resume."
                }
                _ if job_id.is_some() => {
                    "Starts a linked run for this assignment and its prerequisites only."
                }
                _ if run.plan.scope.slice.is_some() => {
                    "Starts a linked run with the same frozen configuration slice and filters."
                }
                _ => "Starts a linked run. The original evidence and outcome remain available.",
            };
            ui.label(format!(
                "{}   /   {}   ·   {explanation}",
                subject, control.command
            ));
            let changed = control.revision != run.revision;
            ui.horizontal(|ui| {
                let denial = self
                    .denial(false)
                    .or(changed.then_some("The run changed. Review the command again."))
                    .or_else(|| {
                        command_denial(
                            run.status,
                            job.map(|j| j.status),
                            control.command,
                            run.plan.revision != current.target.revision,
                        )
                    });
                if call(ui, &format!("Confirm {}", control.command), denial) {
                    self.control(target, id, control);
                }
                if ui.button("Cancel").clicked() {
                    self.work.execution.confirm = None;
                }
                if changed {
                    ui.weak("The run changed. Select the command again.");
                }
            });
        }
    }

    fn control(&mut self, target: Uuid, id: Uuid, control: Control) {
        self.work.execution.confirm = None;
        let selected = control.job_id;
        self.net.submit(
            move |api| async move { api.control(target, id, &control).await },
            move |app, run| app.accept_run(run, selected),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_reopens_the_current_plan_without_starting_work() {
        let ctx = Context::default();
        let client = Client::new("http://127.0.0.1:0", "test-only").unwrap();
        let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        app.work.page = Page::Runs;
        app.work.launch.scope.campaign = "smoke".into();
        app.work.launch.plan = Some(Arc::new(Plan::default()));
        let detail = TargetDetail::default();
        testing::click(&ctx, "Plan a run", |ui| app.runs(ui, &detail));
        assert_eq!(app.work.page, Page::Plan);
        assert_eq!(app.work.launch.scope.campaign, "smoke");
        assert!(app.work.launch.plan.is_some());
        assert!(app.net.write_key().is_none() && !app.net.busy(Slot::Preview));
    }

    #[test]
    fn empty_result_counts_keep_the_job_total_clear_of_the_run_link() {
        let ctx = Context::default();
        let api = Client::new("http://127.0.0.1:0", "test-only-token").unwrap();
        let mut session = Session::new(Network::new(&ctx, api), Theme::MaterialLight);
        let run = RunSummary {
            id: Uuid::new_v4(),
            status: State::Finished,
            ..Default::default()
        };
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            session.run_list(ui, &[&run]);
        });
        frame.textures_delta.clear();
        let bounds = |label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!(!bounds(&short(run.id)).intersects(bounds("0 / 0 jobs")));
    }

    #[tokio::test]
    async fn a_known_uuid_can_be_opened_outside_all_loaded_pages() {
        let context = Context::default();
        let detail = TargetDetail::default();
        let api = Client::new("http://127.0.0.1:0", "test-only-token").unwrap();
        let mut session = Session::new(Network::new(&context, api), Theme::MaterialLight);
        session.selected = Some(detail.target.id);
        let known = Uuid::new_v4();
        session.work.execution.search = known.to_string();
        let mut frame = context.run_ui(Default::default(), |ui| session.runs(ui, &detail));
        let position = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Open by ID" => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                _ => None,
            })
            .expect("open by ID button");
        frame.textures_delta.clear();
        assert!(session.work.execution.selected.is_none());
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            context
                .run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| session.runs(ui, &detail),
                )
                .textures_delta
                .clear();
        }
        assert_eq!(session.work.execution.selected, Some(known));
        assert!(session.net.busy(Slot::Run));
        assert!(!session.net.busy(Slot::OlderRuns));
        session.list_runs(true);
        assert!(!session.net.busy(Slot::Run));
        assert!(session.work.execution.unfinished);
    }

    #[test]
    fn controls_preserve_whole_run_and_job_boundaries() {
        use CommandKind::*;
        assert!(command_denial(State::Stopped, None, Start, false).is_some());
        assert!(command_denial(State::Stopped, None, Resume, false).is_none());
        assert!(command_denial(State::Stopped, Some(State::Stopped), Start, false).is_some());
        assert!(command_denial(State::Running, Some(State::Stopped), Start, false).is_none());
        assert!(command_denial(State::Running, Some(State::Stopped), Abort, false).is_none());
        assert!(command_denial(State::Aborted, None, Resume, false).is_some());
        assert!(command_denial(State::Aborted, None, Retry, true).is_some());
        assert!(command_denial(State::Error, None, Retry, false).is_none());
        assert!(command_denial(State::Stopping, None, Stop, false).is_some());
        assert!(command_denial(State::Running, Some(State::Finished), Rerun, false).is_none());
    }
}
