use super::{widgets::*, *};

#[derive(Default)]
pub(super) struct CatalogView {
    group: String,
    filter: String,
}

fn template(role: &ProgramRole) -> Option<Program> {
    if !matches!(role.ownership.as_str(), "default" | "target") || role.content.is_empty() {
        return None;
    }
    let kind = ProgramKind::ALL
        .iter()
        .find(|k| k.to_string() == role.kind)
        .copied()?;
    Some(Program {
        name: format!("{} copy", role.name),
        kind,
        parent: role.key.clone(),
        content: role.content.clone(),
        ..Default::default()
    })
}

impl Session {
    pub(super) fn models(&mut self) {
        let Some(target) = self.selected else { return };
        self.net.read(
            Slot::Models,
            move |api| async move { api.models(target).await },
            |app, providers| app.work.providers = providers,
        );
    }

    pub(super) fn agents(&mut self, ui: &mut Ui, current: &TargetDetail) {
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Agents.title());
            self.add_button(ui, current, Kind::Agent);
            if action(
                ui,
                "Discover models",
                self.net
                    .busy(Slot::Models)
                    .then_some("Reading model catalogs."),
            ) {
                self.models();
            }
            if self.net.busy(Slot::Models) {
                ui.spinner();
            }
        });
        ui.weak("Each Agent uses a Target-bound thread. Disable an Agent to suspend it without reusing its key.");
        for provider in &self.work.providers {
            ui.horizontal_wrapped(|ui| {
                ui.strong(provider.provider.to_string());
                if provider.available {
                    ui.label(details([
                        provider.version.as_str(),
                        &quantity(provider.models.len(), "model"),
                    ]));
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, "Unavailable");
                }
                ui.weak(display_text(&provider.message));
            });
            if !provider.models.is_empty() {
                ui.collapsing(
                    format!("{} models and reasoning settings", provider.provider),
                    |ui| {
                        for model in &provider.models {
                            ui.label(format!(
                                "{}   •   {}   •   {}",
                                model.name,
                                model.id,
                                model.efforts.join(", ")
                            ));
                        }
                    },
                );
            }
        }
        section(ui, "Program tree");
        for &role in AgentRole::ALL {
            let spec = self
                .catalog
                .roles
                .iter()
                .find(|r| r.kind == "agent" && r.key == role.to_string());
            let title = spec.map_or_else(|| role.to_string().replace('_', " "), |r| r.name.clone());
            let instances: Vec<_> = current
                .definition
                .agents
                .iter()
                .filter(|a| a.role == role)
                .collect();
            let description = spec.map(|r| (r.caller.clone(), r.description.clone()));
            ui.push_id(role, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&title);
                    if let Some((caller, description)) = &description {
                        ui.weak(format!("Caller   {caller}"))
                            .on_hover_text(description);
                    }
                    if action(ui, "+ Instance", self.denial(false)) {
                        let mut editor = Editor::create(current, Kind::Agent);
                        editor.draft.agents.last_mut().unwrap().role = role;
                        self.edit(editor);
                    }
                });
                if instances.is_empty() {
                    ui.weak("No instances configured.");
                }
                for item in instances {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(12.);
                        ui.label(&item.name);
                        ui.monospace(&item.key);
                        ui.weak(format!(
                            "{}  /  {}  /  {}",
                            item.provider, item.model, item.effort
                        ));
                        if item.disabled {
                            ui.weak("Disabled");
                        } else if let Some(provider) = self
                            .work
                            .providers
                            .iter()
                            .find(|p| p.provider == item.provider)
                        {
                            if !provider.available {
                                ui.colored_label(ui.visuals().warn_fg_color, "Offline");
                            } else if !provider.models.iter().any(|m| {
                                m.id == item.model
                                    && (item.effort.is_empty() || m.efforts.contains(&item.effort))
                            }) {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    "Unavailable selection",
                                );
                            }
                        }
                        self.edit_button(ui, current, Kind::Agent, &item.key);
                        if ui.button("Ask Coordinator").clicked() {
                            self.ask_about_item(current, "agent", &item.key, !item.disabled);
                        }
                        if chat::conversational(role) && ui.button("Thread").clicked() {
                            self.conversation(Some(&item.key), None);
                        }
                    });
                }
                ui.separator();
            });
        }
    }

    pub(super) fn programs(&mut self, ui: &mut Ui, current: &TargetDetail) {
        title(ui, Page::Programs.title());
        ui.weak(
            "Core and default Programs are read-only. Clone a template to customize a deterministic workflow for this Target.",
        );
        ui.horizontal_wrapped(|ui| {
            let state = &mut self.work.catalog;
            crate::inputs::select(
                ui,
                "Ownership",
                &mut state.group,
                ["core", "default", "target"],
                "All Programs",
            );
            ui.add(
                TextEdit::singleline(&mut state.filter)
                    .hint_text("Filter name, key or kind")
                    .desired_width(235.),
            );
        });
        let group = self.work.catalog.group.clone();
        let needle = self.work.catalog.filter.to_lowercase();
        let visible = |key: &str, name: &str, kind: &str| {
            format!("{key} {name} {kind}")
                .to_lowercase()
                .contains(&needle)
        };
        if group.is_empty() || group == "target" {
            section(
                ui,
                format!("Target Programs   ·   Revision {}", current.target.revision),
            );
            if current.definition.programs.is_empty() {
                ui.weak("No Target extensions. Choose a template below.");
            }
            for program in current
                .definition
                .programs
                .iter()
                .filter(|p| visible(&p.key, &p.name, &p.kind.to_string()))
            {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&program.name);
                    ui.monospace(&program.key);
                    self.entry_origin(
                        ui,
                        program.origin,
                        Kind::Program,
                        &program.key,
                        !program.active,
                    );
                    ui.weak(format!(
                        "{}   •   {}   •   Parent  {}",
                        program.kind,
                        if program.active { "Active" } else { "Inactive" },
                        program.parent
                    ));
                    self.edit_button(ui, current, Kind::Program, &program.key);
                    if ui.button("Ask Coordinator").clicked() {
                        self.ask_about_item(current, "program", &program.key, program.active);
                    }
                    self.duplicate_button(ui, current, Kind::Program, &program.key);
                });
                ui.collapsing(format!("Inspect {}", program.key), |ui| {
                    if let Some(parent) =
                        self.catalog.roles.iter().find(|r| r.key == program.parent)
                    {
                        ui.columns(2, |cols| {
                            cols[0].strong("Shipped version");
                            cols[0].monospace(&parent.content);
                            cols[1].strong("Target version");
                            cols[1].monospace(&program.content);
                        });
                        if action(ui, "Restore parent content", self.denial(false))
                            && let Some(mut editor) =
                                Editor::existing(current, Kind::Program, &program.key)
                        {
                            let copy = editor
                                .draft
                                .programs
                                .iter_mut()
                                .find(|p| p.key == program.key)
                                .unwrap();
                            copy.content.clone_from(&parent.content);
                            self.edit(editor);
                        }
                    } else {
                        ui.monospace(&program.content);
                    }
                });
                ui.separator();
            }
        }
        section(ui, "Release catalog");
        let roles = self.catalog.roles.clone();
        for role in roles.iter().filter(|role| {
            role.kind != "agent"
                && (group.is_empty() || role.ownership == group)
                && visible(&role.key, &role.name, &role.kind)
        }) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&role.name);
                ui.weak(if role.ownership == role.kind {
                    role.ownership.clone()
                } else {
                    format!("{}   •   {}", role.ownership, role.kind)
                });
                if let Some(copy) = template(role)
                    && action(ui, "Clone into Target", self.denial(false))
                {
                    let mut editor = Editor::create(current, Kind::Program);
                    *editor.draft.programs.last_mut().unwrap() = copy;
                    self.edit(editor);
                }
                if role.kind == "script" && ui.link(Page::Cases.title()).clicked() {
                    self.navigate(Page::Cases);
                }
            });
            ui.label(&role.description);
            ui.collapsing(format!("Contract   /   {}",role.key),|ui| {
                ui.label(format!("Caller   {}",role.caller));
                ui.monospace(&role.digest);
                if !role.content.is_empty() { ui.monospace(&role.content); }
                match role.kind.as_str() {
                    "parser" => { ui.weak("Parsers shape structured observations. Changing them may change future verdicts."); }
                    "renderer" => {ui.weak("A report template changes presentation only. It cannot change a verdict.");}
                    _ => {}
                }
            });
            ui.separator();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_cloneable_templates_produce_inactive_target_programs() {
        let mut role = ProgramRole {
            ownership: "core".into(),
            kind: "parser".into(),
            key: "result_parser".into(),
            content: "{}".into(),
            ..Default::default()
        };
        assert!(template(&role).is_none());
        role.ownership = "default".into();
        let copy = template(&role).unwrap();
        assert_eq!(copy.parent, role.key);
        assert!(!copy.active);
        assert!(copy.key.is_empty());
        assert_eq!(copy.content, role.content);
        role.kind = "agent".into();
        assert!(template(&role).is_none());
    }
}
