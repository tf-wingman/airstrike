use super::{widgets::*, *};

#[derive(Default)]
pub(super) struct Library {
    pub case: String,
    pub filter: String,
    pub campaign: String,
    prior: Option<Arc<Run>>,
}

impl Session {
    pub(super) fn open_case(&mut self, key: &str) {
        self.work.library.case = key.to_owned();
        self.work.library.filter.clear();
        self.work.library.prior = None;
        self.net.cancel(Slot::History);
        self.navigate(Page::Cases);
    }

    pub(super) fn duplicate_button(
        &mut self,
        ui: &mut Ui,
        current: &TargetDetail,
        kind: Kind,
        key: &str,
    ) {
        if action(ui, "Duplicate", self.denial(false))
            && let Some(mut editor) = Editor::existing(current, kind, key)
        {
            match editor.duplicate() {
                Ok(()) => self.edit(editor),
                Err(error) => self.error = Some(format!("Could not duplicate {key}. {error}")),
            }
        }
    }

    pub(super) fn cases(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let d = &current.definition;
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Cases.title());
            self.add_button(ui, current, Kind::Case);
            if ui.link("Review requirements").clicked() {
                self.working_matrix();
            }
        });
        ui.weak("Each test case runs steps and evaluates assertions for the expected behaviors in Spec Matrices.");
        ui.add(
            TextEdit::singleline(&mut self.work.library.filter)
                .hint_text("Find a test case by name, key or tag")
                .desired_width(290.),
        );
        let query = self.work.library.filter.trim().to_lowercase();
        let visible: Vec<_> = d
            .cases
            .iter()
            .filter(|c| {
                query.is_empty()
                    || format!("{} {} {}", c.key, c.name, c.tags.join(" "))
                        .to_lowercase()
                        .contains(&query)
            })
            .collect();
        ui.horizontal_wrapped(|ui| {
            for entry in &visible {
                let name = if entry.disabled {
                    format!("{} · Disabled", entry.name)
                } else {
                    entry.name.clone()
                };
                if ui
                    .selectable_label(self.work.library.case == entry.key, name)
                    .clicked()
                {
                    self.work.library.case.clone_from(&entry.key);
                    self.work.library.prior = None;
                    self.net.cancel(Slot::History);
                }
            }
        });
        let Some(case) = visible
            .iter()
            .find(|c| c.key == self.work.library.case)
            .or_else(|| visible.first())
            .copied()
        else {
            self.work.library.case.clear();
            ui.weak(if d.cases.is_empty() {
                "Add a test case to cover one or more expected behaviors."
            } else {
                "No test cases match the search."
            });
            return;
        };
        if self.work.library.case != case.key {
            self.work.library.case.clone_from(&case.key);
            self.work.library.prior = None;
            self.net.cancel(Slot::History);
        }
        section(ui, &case.name);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(&case.key);
            ui.weak(format!("Revision {}", current.target.revision));
            self.entry_origin(ui, case.origin, Kind::Case, &case.key, true);
            self.edit_button(ui, current, Kind::Case, &case.key);
            if ui.button("Ask Coordinator").clicked() {
                self.ask_about(self.work.chat_view(current));
            }
            self.duplicate_button(ui, current, Kind::Case, &case.key);
            if call(
                ui,
                "Start run",
                self.denial(false)
                    .or(case.disabled.then_some("This test case is disabled.")),
            ) {
                self.plan(LaunchScope {
                    cases: vec![case.key.clone()],
                    ..Default::default()
                });
            }
        });
        if !case.description.is_empty() {
            ui.label(&case.description);
        }
        let trials = case.trials.max(1);
        let threshold = if case.min_pass == 0 {
            trials
        } else {
            case.min_pass
        };
        ui.label(format!(
            "Pass threshold   {threshold} of {}   •   {}",
            quantity(trials as usize, "trial"),
            quantity(case.steps.len(), "step")
        ));
        if !case.fixture.is_empty() {
            ui.label(format!("Fixture   {}", case.fixture));
        }
        if !case.build.is_empty() {
            ui.label(format!("Build   {}", case.build));
        }
        if !case.labels.is_empty() {
            ui.label(format!(
                "Required capabilities   {}",
                plan::configuration(&case.labels)
            ));
        }
        if !case.requires.is_empty() {
            ui.label(format!("Prerequisites   {}", case.requires.join(", ")));
        }
        for (i, step) in case.steps.iter().enumerate() {
            ui.push_id(&step.key, |ui| {
                ui.collapsing(
                    format!(
                        "{}. {}   ·   {}",
                        i + 1,
                        details([step.name.as_str(), step.action.as_str()]),
                        quantity(step.behaviors.len(), "assertion")
                    ),
                    |ui| {
                        if let Some(a) = d.actions.iter().find(|a| a.key == step.action) {
                            ui.strong(&a.name);
                            ui.label(&a.precondition);
                        }
                        for b in d
                            .behaviors
                            .iter()
                            .filter(|b| step.behaviors.contains(&b.key))
                        {
                            ui.label(format!(
                                "{}   •   {}   •   {} {} {}",
                                b.name,
                                b.expectation,
                                b.check.field,
                                b.check.comparison,
                                b.check.value
                            ));
                            if !b.check.judge.is_empty() {
                                ui.label(format!(
                                    "Judge   {}    {}",
                                    b.check.judge, b.check.rubric
                                ));
                            }
                        }
                        ui.label(format!(
                            "Timeout   {} ms",
                            if step.timeout_ms == 0 {
                                30_000
                            } else {
                                step.timeout_ms
                            }
                        ));
                        json(ui, &step.task);
                    },
                );
            });
        }
        ui.collapsing("Working definition", |ui| json(ui, case));
        section(ui, "Execution history");
        self.history_controls(ui);
        let runs = self.work.history.rows.clone();
        let history: Vec<_> = runs
            .iter()
            .filter(|r| r.cases.contains(&case.key))
            .collect();
        if history.is_empty() {
            ui.weak("No runs for this test case in the loaded history.");
        }
        for summary in history {
            ui.horizontal_wrapped(|ui| {
                if ui.link(short(summary.id)).clicked() {
                    self.open_run(summary.id, None);
                }
                ui.weak(summary.created_at.format("%Y-%m-%d %H:%M UTC").to_string());
                ui.label(details([
                    self.work.history.status(summary).as_str(),
                    &summary.source_revision,
                    &summary.hosts.join(", "),
                ]));
                if !summary.scope.campaign.is_empty() {
                    ui.weak(&summary.scope.campaign);
                }
                if let Some(identity) = plan::slice_identity(&summary.scope) {
                    ui.weak(identity);
                }
                if ui.button("Compare & inspect jobs").clicked() {
                    let id = current.target.id;
                    let run_id = summary.id;
                    self.net.read(
                        Slot::History,
                        move |api| async move { api.run(id, run_id).await },
                        |app, run| app.work.library.prior = Some(Arc::new(run)),
                    );
                }
            });
            if let Some(prior) = self.work.library.prior.clone()
                && prior.id == summary.id
            {
                plan::slice_label(ui, &prior.plan);
                if let Some(frozen) = prior
                    .plan
                    .definition
                    .cases
                    .iter()
                    .find(|c| c.key == case.key)
                {
                    ui.strong(format!(
                        "Frozen revision {}   ·   {}",
                        prior.plan.revision,
                        if frozen == case {
                            "Same definition"
                        } else {
                            "Definition changed"
                        }
                    ));
                    if frozen != case {
                        ui.columns(2, |cols| {
                            cols[0].strong("Frozen");
                            json(&mut cols[0], frozen);
                            cols[1].strong("Working");
                            json(&mut cols[1], case);
                        });
                    }
                }
                for assignment in prior.plan.assignments.iter().filter(|a| a.case == case.key) {
                    for job in prior
                        .jobs
                        .iter()
                        .filter(|j| j.assignment_key == assignment.key)
                    {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(format!("Job {}", short(job.id))).clicked() {
                                self.open_run(prior.id, Some(job.id));
                            }
                            ui.label(format!(
                                "{}   •   {}   •   {}",
                                super::plan::configuration(&assignment.config),
                                job.host,
                                job.status
                            ));
                        });
                    }
                }
            }
            ui.separator();
        }
    }

    pub(super) fn campaigns(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let d = &current.definition;
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Campaigns.title());
            self.add_button(ui, current, Kind::Campaign);
        });
        let selection = &mut self.work.library.campaign;
        if !d.campaigns.iter().any(|c| &c.key == selection)
            && let Some(first) = d.campaigns.first()
        {
            selection.clone_from(&first.key);
        }
        ui.horizontal_wrapped(|ui| {
            for item in &d.campaigns {
                ui.selectable_value(selection, item.key.clone(), &item.name);
            }
        });
        let Some(campaign) = d.campaigns.iter().find(|c| &c.key == selection) else {
            ui.weak(
                "Create a reusable selection of test cases, expected behaviors and configurations.",
            );
            return;
        };
        section(ui, &campaign.name);
        ui.horizontal_wrapped(|ui| {
            ui.monospace(&campaign.key);
            self.entry_origin(
                ui,
                campaign.origin,
                Kind::Campaign,
                &campaign.key,
                !campaign.retired,
            );
            ui.label(campaign.policy.to_string());
            if campaign.retired {
                ui.weak("Retired");
            }
            self.edit_button(ui, current, Kind::Campaign, &campaign.key);
            if ui.button("Ask Coordinator").clicked() {
                self.ask_about(self.work.chat_view(current));
            }
            self.duplicate_button(ui, current, Kind::Campaign, &campaign.key);
            if call(
                ui,
                "Start run",
                self.denial(false).or(campaign
                    .retired
                    .then_some("Restore this campaign before starting.")),
            ) {
                self.plan(LaunchScope {
                    campaign: campaign.key.clone(),
                    ..Default::default()
                });
            }
        });
        if !campaign.description.is_empty() {
            ui.label(&campaign.description);
        }
        ui.strong("Test case selector");
        if campaign.cases.is_empty() {
            ui.weak("All test cases matching the other selectors.");
        }
        ui.horizontal_wrapped(|ui| {
            for key in &campaign.cases {
                if ui.link(key).clicked() {
                    self.open_case(key);
                }
            }
        });
        if !campaign.behaviors.is_empty() {
            ui.label(format!(
                "Expected behaviors    {}",
                campaign.behaviors.join(", ")
            ));
        }
        for (key, values) in &campaign.when {
            ui.label(format!("{key}    {}", values.join(", ")));
        }
        ui.weak("Preview the campaign to see selected test cases, placements and exclusions.");
        section(ui, "Campaign history");
        self.history_controls(ui);
        let runs = self.work.history.rows.clone();
        self.run_list(
            ui,
            &runs
                .iter()
                .filter(|r| r.scope.campaign == campaign.key)
                .collect::<Vec<_>>(),
        );
    }
}
