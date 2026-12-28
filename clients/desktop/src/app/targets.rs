use super::{widgets::*, *};
use crate::inputs::{field, multiline};

impl Session {
    pub(super) fn picker(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            title(ui, "Targets");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if call(
                    ui,
                    "+ New Target",
                    if !self.me.as_ref().is_some_and(|actor| actor.admin) {
                        Some("Administrator access required.")
                    } else {
                        self.stale.then_some("Refresh to reconnect.")
                    },
                ) {
                    self.create = Some(CreateTarget::default());
                    self.error = None;
                }
            });
        });
        if let Some(form) = &mut self.create {
            section(ui, "Register a source");
            ui.weak("Use a source visible to the server. Registering a Target does not start any tests.");
            field(ui, "Name", &mut form.name);
            field(ui, "Source", &mut form.source);
            field(ui, "Source revision", &mut form.source_revision);
            multiline(ui, "Description", &mut form.description, 2);
            let draft = form.clone();
            let denied = if self.net.write_key().is_some() || self.stale {
                Some("Wait for the server.")
            } else if draft.name.trim().is_empty() {
                Some("Enter a Target name.")
            } else {
                None
            };
            ui.horizontal(|ui| {
                if call(ui, "Create Target", denied) {
                    self.net.submit(
                        move |api| async move { api.create_target(&draft).await },
                        |app, target| app.switch(Some(target.id)),
                    );
                }
                if ui.button("Cancel").clicked() {
                    self.create = None;
                }
            });
            ui.separator();
        }
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .desired_width(295.)
                    .hint_text("Filter by Target name or source"),
            );
            ui.checkbox(&mut self.archived, "Include archived");
        });
        ui.add_space(5.);
        ui.separator();
        let filter = self.search.trim().to_lowercase();
        let mut open = None;
        let mut count = 0;
        for target in &self.targets {
            if target.archived && !self.archived {
                continue;
            }
            if !filter.is_empty()
                && !target.name.to_lowercase().contains(&filter)
                && !target.source.to_lowercase().contains(&filter)
            {
                continue;
            }
            count += 1;
            ui.horizontal(|ui| {
                let width = ui.available_width();
                ui.vertical(|ui| {
                    ui.set_width(width * 0.38);
                    if ui.link(RichText::new(&target.name).size(16.)).clicked() {
                        open = Some(target.id);
                    }
                    clip(ui, &target.source, ui.available_width());
                });
                ui.vertical(|ui| {
                    ui.set_width(width * 0.23);
                    ui.strong(format!("Revision {}", target.revision));
                    clip(ui, &target.source_revision, ui.available_width());
                });
                ui.vertical(|ui| {
                    ui.set_width(width * 0.21);
                    ui.label(if target.archived {
                        "Archived".to_string()
                    } else {
                        target.access.to_string()
                    });
                    ui.weak(target.updated_at.format("%Y-%m-%d %H:%M UTC").to_string());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(
                        ui,
                        "Open",
                        self.net.write_key().map(|_| "A command is pending."),
                    ) {
                        open = Some(target.id);
                    }
                });
            });
            ui.separator();
        }
        if count == 0 {
            ui.add_space(22.);
            if self.targets.is_empty() {
                ui.strong("No Targets yet");
                ui.weak("Register a source above or ask its owner for access.");
            } else {
                ui.weak("No Targets match these filters.");
            }
        }
        if let Some(id) = open
            && self.net.write_key().is_none()
        {
            self.switch(Some(id));
        }
    }

    pub(super) fn overview(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let d = &current.definition;
        ui.horizontal_wrapped(|ui| {
            title(ui, "Overview");
            if call(ui, "Start run", self.denial(false)) {
                self.plan(LaunchScope::default());
            }
            if ui.button("Hosts & resources").clicked() {
                self.navigate(Page::Hosts);
            }
            if ui.button("Test cases").clicked() {
                self.navigate(Page::Cases);
            }
            if ui.button("Campaigns").clicked() {
                self.navigate(Page::Campaigns);
            }
            if ui.button("Action matrix").clicked() {
                self.working_matrix();
            }
            if ui.button("Results").clicked() {
                self.navigate(Page::Results);
            }
            if ui.button("Chat").clicked() {
                self.conversation(None, None);
            }
            if ui.button("Agents").clicked() {
                self.navigate(Page::Agents);
            }
            if ui.button("Programs").clicked() {
                self.navigate(Page::Programs);
            }
            if ui.button("Incidents").clicked() {
                self.navigate(Page::Incidents);
            }
            if ui.button("Settings").clicked() {
                self.navigate(Page::Settings);
            }
            if ui.button("Runs & jobs").clicked() {
                self.navigate(Page::Runs);
            }
        });
        if !current.target.description.is_empty() {
            ui.label(&current.target.description);
        }
        ui.monospace(&current.target.source);
        if let Some(reason) = self.denial(false) {
            ui.weak(reason);
        }
        let incidents = self.work.incidents.items.clone();
        for issue in incidents
            .iter()
            .filter(|item| !incidents::closed(item))
            .take(4)
        {
            if ui
                .link(format!("{}   •   {}", issue.status, issue.title))
                .clicked()
            {
                self.incident(issue.id);
            }
        }
        section(ui, "Latest activity");
        if self.work.runs.is_empty() {
            ui.weak("No runs yet. Define a Host, an action and a case to plan the first run.");
        }
        let runs = self.work.runs.clone();
        if !runs.is_empty() {
            if let Some(previous) = results::previous(&runs, &runs[0]) {
                results::comparison(ui, &runs[0], previous);
            }
            self.run_list(ui, &runs.iter().take(5).collect::<Vec<_>>());
        }
        section(ui, "Working definition");
        ui.horizontal_wrapped(|ui| {
            for (kind, n) in [
                (Kind::Host, d.hosts.len()),
                (Kind::Resource, d.resources.len()),
                (Kind::Dimension, d.dimensions.len()),
                (Kind::Exclusion, d.exclusions.len()),
                (Kind::Action, d.actions.len()),
                (Kind::Behavior, d.behaviors.len()),
                (Kind::Case, d.cases.len()),
                (Kind::Campaign, d.campaigns.len()),
                (Kind::Agent, d.agents.len()),
            ] {
                let owner = matches!(kind, Kind::Host | Kind::Resource);
                if action(ui, &format!("+ {} ({n})", kind.label()), self.denial(owner)) {
                    self.edit(Editor::create(current, kind));
                }
            }
            if action(ui, "Edit definition JSON", self.denial(false)) {
                self.edit(Editor::create(current, Kind::Definition));
            }
        });
        ui.collapsing("Inspect current definition", |ui| json(ui, d));
    }
}
