use super::{widgets::*, *};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Inventory {
    pub host: String,
    probes: BTreeMap<String, (i32, ProbeResult)>,
    tab: Tab,
    filter: String,
}

impl Inventory {
    pub(super) fn visible_host<'a>(&self, def: &'a Definition) -> Option<&'a Host> {
        if self.tab != Tab::Hosts {
            return None;
        }
        let needle = self.filter.to_lowercase();
        def.hosts
            .iter()
            .find(|host| host.key == self.host && matches_host(host, &needle))
    }

    fn probe_for(&self, host: &str, revision: i32) -> Option<&ProbeResult> {
        self.probes
            .get(host)
            .filter(|(observed, _)| *observed == revision)
            .map(|(_, probe)| probe)
    }
}

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Hosts,
    Resources,
    Matrix,
    Bindings,
}

impl Session {
    pub(super) fn add_button(&mut self, ui: &mut Ui, current: &TargetDetail, kind: Kind) {
        let owner = matches!(kind, Kind::Host | Kind::Resource);
        if action(ui, &format!("+ Add {}", kind.label()), self.denial(owner)) {
            self.edit(Editor::create(current, kind));
        }
    }

    pub(super) fn edit_button(
        &mut self,
        ui: &mut Ui,
        current: &TargetDetail,
        kind: Kind,
        key: &str,
    ) {
        let owner = matches!(kind, Kind::Host | Kind::Resource);
        if action(ui, "Edit", self.denial(owner))
            && let Some(editor) = Editor::existing(current, kind, key)
        {
            self.edit(editor);
        }
    }

    pub(super) fn hosts(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let d = &current.definition;
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Hosts.title());
            self.add_button(ui, current, Kind::Host);
            self.add_button(ui, current, Kind::Resource);
        });
        ui.horizontal_wrapped(|ui| {
            let inventory = &mut self.work.inventory;
            ui.selectable_value(
                &mut inventory.tab,
                Tab::Hosts,
                format!("Hosts  {}", d.hosts.len()),
            );
            ui.selectable_value(
                &mut inventory.tab,
                Tab::Resources,
                format!("Resources  {}", d.resources.len()),
            );
            ui.selectable_value(&mut inventory.tab, Tab::Matrix, "Resource matrix");
            ui.selectable_value(&mut inventory.tab, Tab::Bindings, "Bindings");
        });
        ui.separator();
        match self.work.inventory.tab {
            Tab::Hosts => {
                if d.hosts.is_empty() {
                    ui.strong("No Hosts in this Target");
                    ui.weak("Add a Host and select a local or SSH binding configured by the server operator.");
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    let inventory = &mut self.work.inventory;
                    ui.add(
                        TextEdit::singleline(&mut inventory.filter)
                            .hint_text("Find Host")
                            .desired_width(165.),
                    );
                    let needle = inventory.filter.to_lowercase();
                    for host in &d.hosts {
                        if !matches_host(host, &needle) {
                            continue;
                        }
                        ui.selectable_value(&mut inventory.host, host.key.clone(), &host.name);
                    }
                });
                let selection = &self.work.inventory.host;
                let needle = self.work.inventory.filter.to_lowercase();
                let visible = |host: &&Host| matches_host(host, &needle);
                if let Some(host) = d
                    .hosts
                    .iter()
                    .filter(visible)
                    .find(|h| &h.key == selection)
                    .or_else(|| d.hosts.iter().find(visible))
                {
                    self.work.inventory.host.clone_from(&host.key);
                    self.host_detail(ui, current, host);
                } else {
                    ui.weak("No Hosts match the search.");
                }
            }
            Tab::Resources => {
                if d.resources.is_empty() {
                    ui.weak("No additional resources declared.");
                }
                for r in &d.resources {
                    self.resource(ui, current, r);
                }
            }
            Tab::Matrix => {
                ui.weak("Declared capacity by Host. Shared resources list the same pool under each eligible Host.");
                if d.hosts.is_empty() {
                    ui.weak("Add a Host to view capacity.");
                    return;
                }
                let units: std::collections::BTreeSet<_> =
                    d.hosts.iter().flat_map(|h| h.capacity.keys()).collect();
                ScrollArea::horizontal()
                    .id_salt("resource-matrix")
                    .show(ui, |ui| {
                        egui::Grid::new("capacity")
                            .striped(true)
                            .spacing([20., 8.])
                            .show(ui, |ui| {
                                ui.strong("Resource");
                                for host in &d.hosts {
                                    ui.strong(&host.name);
                                }
                                ui.end_row();
                                ui.label("Parallel jobs");
                                for host in &d.hosts {
                                    ui.label(if host.disabled {
                                        "Disabled".into()
                                    } else {
                                        host.parallelism.max(1).to_string()
                                    });
                                }
                                ui.end_row();
                                for key in units {
                                    ui.label(key);
                                    for host in &d.hosts {
                                        ui.label(
                                            host.capacity
                                                .get(key)
                                                .map_or("–".into(), u32::to_string),
                                        );
                                    }
                                    ui.end_row();
                                }
                                for r in &d.resources {
                                    if ui.link(&r.name).clicked() {
                                        self.work.inventory.tab = Tab::Resources;
                                    }
                                    for host in &d.hosts {
                                        ui.label(if !attached(r, host) {
                                            "–".into()
                                        } else if r.disabled || host.disabled {
                                            "Disabled".into()
                                        } else {
                                            format!("{} {}", r.capacity, r.unit)
                                        });
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            }
            Tab::Bindings => {
                if ui.button("Refresh bindings").clicked() {
                    self.load_bindings();
                }
                ui.weak("Bindings authorize connections, commands and destinations. Only an operator can configure them on the server.");
                if self.work.bindings.is_empty() {
                    ui.label("No bindings are visible.");
                }
                for binding in &self.work.bindings {
                    section(ui, format!("{}   ·   {}", binding.name, binding.key));
                    ui.label(format!(
                        "{}  /  {}  /  {}  •  {}",
                        binding.transport,
                        binding.platform,
                        binding.architecture,
                        if binding.enabled {
                            "Enabled"
                        } else {
                            "Disabled"
                        }
                    ));
                    ui.label(format!(
                        "Browser   {}     Sandbox   {}",
                        binding.browser, binding.sandbox
                    ));
                    ui.label(format!("Commands    {}", binding.commands.join(", ")));
                    ui.label(format!("Origins    {}", binding.origins.join(", ")));
                }
            }
        }
    }

    fn host_detail(&mut self, ui: &mut Ui, current: &TargetDetail, host: &Host) {
        let id = current.target.id;
        let key = &host.key;
        let denial = self
            .denial(false)
            .or(host.disabled.then_some("Host disabled."))
            .or(host.binding.is_empty().then_some("Choose a binding first."));
        ui.horizontal_wrapped(|ui| {
            ui.strong(&host.name);
            ui.monospace(key);
            self.entry_origin(ui, host.origin, Kind::Host, key, host.binding.is_empty());
            self.edit_button(ui, current, Kind::Host, key);
            if ui.button("Ask Coordinator").clicked() {
                self.ask_about(self.work.chat_view(current));
            }
            if action(ui, "Probe", denial) {
                let request = ProbeRequest { host: key.clone() };
                let revision = current.target.revision;
                self.net.submit(
                    move |api| async move { api.probe(id, &request).await },
                    move |app, result| {
                        app.work
                            .inventory
                            .probes
                            .insert(result.host.clone(), (revision, result));
                    },
                );
            }
            if call(
                ui,
                "Start run",
                denial.or((!host.test).then_some("Enable the test role to pin this Host.")),
            ) {
                self.plan(LaunchScope {
                    host: key.clone(),
                    ..Default::default()
                });
            }
        });
        let role = match (host.build, host.test) {
            (true, true) => "Build and test",
            (true, false) => "Build",
            (false, true) => "Test",
            (false, false) => "No execution role",
        };
        let platform = [
            host.transport.to_string(),
            host.platform.clone(),
            host.architecture.clone(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("   •   ");
        let binding = if host.binding.is_empty() {
            "Unbound"
        } else {
            &host.binding
        };
        ui.label(format!(
            "{platform}   •   {role}   •   {}",
            if host.disabled { "Disabled" } else { "Enabled" }
        ));
        ui.label(format!(
            "Binding   {binding}    •    Parallel jobs    {}",
            host.parallelism.max(1)
        ));
        if let Some(probe) = self.work.inventory.probe_for(key, current.target.revision) {
            let p = self.theme.palette();
            ui.colored_label(
                rgb(if probe.available { p.green } else { p.yellow }),
                format!(
                    "{}   ·   {}   ·   {} {}",
                    probe.observed_at.format("%H:%M UTC"),
                    display_text(&probe.message),
                    probe.platform,
                    probe.architecture
                ),
            );
        } else {
            ui.weak("No probe results for this revision in this session.");
        }
        if !host.notes.is_empty() {
            ui.label(&host.notes);
        }
        for (name, amount) in &host.capacity {
            ui.label(format!("{name}    {amount}"));
        }
        if !host.labels.is_empty() {
            ui.label(format!(
                "Capabilities   {}",
                super::plan::configuration(&host.labels)
            ));
        }
        section(ui, "Attached resources");
        let attached_resources: Vec<_> = current
            .definition
            .resources
            .iter()
            .filter(|r| attached(r, host))
            .collect();
        if attached_resources.is_empty() {
            ui.weak("No additional resources.");
        }
        for resource in attached_resources {
            self.resource(ui, current, resource);
        }
        let runs = self.work.history.rows.clone();
        let history: Vec<_> = runs
            .iter()
            .filter(|r| r.scope.host == *key || r.hosts.contains(key))
            .collect();
        let active = history
            .iter()
            .filter(|r| self.work.history.open(r.id))
            .count();
        section(ui, format!("Run history   ·   {active} unfinished"));
        if active > 0 {
            ui.weak("Review unfinished jobs before disabling or removing this Host.");
        }
        self.history_controls(ui);
        self.run_list(ui, &history);
    }

    fn resource(&mut self, ui: &mut Ui, current: &TargetDetail, r: &Resource) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&r.name);
            ui.monospace(&r.key);
            self.entry_origin(ui, r.origin, Kind::Resource, &r.key, r.disabled);
            ui.label(format!("{}   ·   {} {}", r.kind, r.capacity, r.unit));
            ui.weak(if r.hosts.is_empty() {
                "Any Host".into()
            } else {
                r.hosts.join(", ")
            });
            if r.disabled {
                ui.weak("Disabled");
            }
            self.edit_button(ui, current, Kind::Resource, &r.key);
            if ui.button("Ask Coordinator").clicked() {
                self.ask_about_item(current, "resource", &r.key, !r.disabled);
            }
        });
        if !r.notes.is_empty() {
            ui.label(&r.notes);
        }
        ui.separator();
    }
}

fn attached(resource: &Resource, host: &Host) -> bool {
    resource.hosts.is_empty() || resource.hosts.contains(&host.key)
}

fn matches_host(host: &Host, needle: &str) -> bool {
    [
        &host.key,
        &host.name,
        &host.platform,
        &host.architecture,
        &host.binding,
    ]
    .iter()
    .any(|s| s.to_lowercase().contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_capabilities_use_the_saved_labels() {
        let ctx = Context::default();
        let client = Client::new("http://127.0.0.1:0", "test-only").unwrap();
        let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
        let current: TargetDetail = serde_json::from_value(serde_json::json!({
            "definition": {"hosts":[{"key":"worker","labels":{"gpu":"yes"}}]}
        }))
        .unwrap();
        let mut frame = ctx.run_ui(Default::default(), |ui| app.hosts(ui, &current));
        frame.textures_delta.clear();
        assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text().starts_with("Capabilities") && t.galley.text().contains("gpu=yes")
        )));
    }

    #[test]
    fn a_reused_host_key_cannot_inherit_a_previous_revisions_probe() {
        let mut inventory = Inventory::default();
        inventory
            .probes
            .insert("builder".into(), (3, ProbeResult::default()));
        assert!(inventory.probe_for("builder", 3).is_some());
        assert!(inventory.probe_for("builder", 4).is_none());
        assert!(inventory.probe_for("worker", 3).is_none());
    }
}
