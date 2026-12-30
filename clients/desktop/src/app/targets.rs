use super::{widgets::*, *};
use crate::inputs::{field, multiline};

fn inferred_count(d: &Definition) -> usize {
    d.hosts
        .iter()
        .map(|v| v.origin)
        .chain(d.resources.iter().map(|v| v.origin))
        .chain(d.dimensions.iter().map(|v| v.origin))
        .chain(d.matrices.iter().map(|v| v.origin))
        .chain(d.campaigns.iter().map(|v| v.origin))
        .chain(d.programs.iter().map(|v| v.origin))
        .chain(d.actions.iter().map(|v| Some(v.origin)))
        .chain(d.behaviors.iter().map(|v| Some(v.origin)))
        .chain(d.cases.iter().map(|v| Some(v.origin)))
        .filter(|origin| *origin == Some(Origin::Inferred))
        .count()
}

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
            if ui.button("Ask Coordinator").clicked() {
                self.ask_coordinator(None);
            }
        });
        if !current.target.description.is_empty() {
            ui.label(&current.target.description);
        }
        if !current.target.source.is_empty() {
            ui.monospace(&current.target.source);
        }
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
        if self.work.history.rows.is_empty() {
            ui.weak(
                "No runs yet. Define a Host, an operation and a test case to plan the first run.",
            );
        }
        let runs = self.work.history.rows.clone();
        if !runs.is_empty() {
            let count = self.work.history.open_count();
            ui.horizontal_wrapped(|ui| {
                if ui.link("Browse history").clicked() {
                    self.list_runs(false);
                }
                if count != 0 && ui.link(format!("View {count} unfinished")).clicked() {
                    self.list_runs(true);
                }
            });
            if let Some(previous) = results::previous(&runs, &runs[0]) {
                results::comparison(ui, &runs[0], previous);
            }
            self.run_list(ui, &runs.iter().take(5).collect::<Vec<_>>());
        }
        section(
            ui,
            format!(
                "Working definition   •   Revision {}",
                current.target.revision
            ),
        );
        let approvals = inferred_count(d);
        if approvals > 0 {
            ui.label(format!("Inferred entries awaiting review   {approvals}"));
        }
        for (page, summary) in [
            (
                Page::Hosts,
                format!(
                    "{}    ·    {}",
                    quantity(d.hosts.len(), "Host"),
                    quantity(d.resources.len(), "resource")
                ),
            ),
            (
                Page::Matrix,
                format!(
                    "{}    ·    {}    ·    {}    ·    {}",
                    quantity(d.matrices.len(), "table"),
                    quantity(d.actions.len(), "operation"),
                    quantity(d.behaviors.len(), "expected behavior"),
                    quantity(d.dimensions.len(), "parameter")
                ),
            ),
            (
                Page::Cases,
                format!(
                    "{}    ·    {} disabled",
                    quantity(d.cases.len(), "test case"),
                    d.cases.iter().filter(|c| c.disabled).count()
                ),
            ),
            (
                Page::Campaigns,
                quantity(
                    d.campaigns.iter().filter(|c| !c.retired).count(),
                    "active campaign",
                ),
            ),
            (Page::Programs, quantity(d.programs.len(), "Target Program")),
        ] {
            ui.horizontal_wrapped(|ui| {
                if ui.link(page.title()).clicked() {
                    self.route(page);
                }
                ui.weak(summary);
            });
        }
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Edit definition JSON", self.denial(false)) {
                self.edit(Editor::create(current, Kind::Definition));
            }
            if ui.button("Inspect revisions").clicked() {
                self.route(Page::Settings);
            }
        });
        ui.collapsing("Inspect current definition", |ui| json(ui, d));
    }
}

#[test]
fn overview_counts_only_inferred_entries_in_each_collection() {
    let mut definition = serde_json::json!({});
    for name in [
        "hosts",
        "resources",
        "dimensions",
        "matrices",
        "campaigns",
        "programs",
        "actions",
        "behaviors",
        "cases",
    ] {
        definition[name] = serde_json::json!([
            {}, {"origin":"manual"}, {"origin":"approved"}, {"origin":"inferred"}
        ]);
    }
    assert_eq!(
        inferred_count(&serde_json::from_value(definition).unwrap()),
        9
    );
}
