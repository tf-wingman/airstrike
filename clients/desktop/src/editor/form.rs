use super::{Editor, Kind, case};
use crate::{
    appearance::primary,
    inputs::{
        choice, field, filters, labels, multiline, multiple, number, quantities, select, strings,
    },
};
use airstrike_model::*;
use eframe::egui::{self, Button, Context, Id, Modal, ScrollArea, TextEdit, Ui};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SaveState {
    Ready,
    Sending,
    Uncertain(uuid::Uuid),
}

pub enum EditorAction {
    Cancel,
    Reconcile,
    Save(Box<SaveDefinition>),
}

pub struct FormData<'a> {
    pub bindings: &'a [Binding],
    pub providers: &'a [ProviderCatalog],
    pub current: &'a TargetDetail,
    pub denial: Option<&'a str>,
    pub state: SaveState,
    pub error: Option<&'a str>,
}

impl Editor {
    pub fn show(&mut self, ctx: &Context, data: &FormData<'_>) -> Option<EditorAction> {
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(18);
        Modal::new(Id::unique(self.window_id))
            .frame(frame)
            .show(ctx, |ui| self.content(ui, data))
            .inner
    }

    fn content(&mut self, ui: &mut Ui, data: &FormData<'_>) -> Option<EditorAction> {
        let mut result = None;
        let area = ui.ctx().content_rect();
        let editable = data.state == SaveState::Ready;
        let stale = data.current.target.revision != self.revision;
        ui.set_width((area.width() - 100.).clamp(350., 730.));
        ui.horizontal(|ui| {
            ui.heading(self.title());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{}   /   Revision {}",
                        data.current.target.name, self.revision
                    ))
                    .weak(),
                )
                .truncate(),
            );
        });
        if stale && editable {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Revision {} is now current. Copy the draft before reopening the editor.",
                    data.current.target.revision
                ),
            );
        }
        if let Some(error) = self.error.as_deref().or(data.error) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.kind != Kind::Definition && !self.removing {
            ui.add_enabled_ui(editable, |ui| self.tabs(ui));
            if !stale && let Some(origin) = self.correction_origin(&data.current.definition) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Currently {origin}. Saving a direct edit marks this entry as manual unless you explicitly change its origin."),
                );
            }
        }
        ui.separator();
        ScrollArea::vertical()
            .max_height((area.height() - 295.).max(160.))
            .id_salt("fields")
            .show(ui, |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    ui.set_min_width(ui.available_width());
                    if self.removing {
                        ui.label(format!("Remove {} from future plans? Accepted runs keep their frozen definition.",
                            self.key.as_deref().unwrap_or_default()));
                        ui.weak("References must be updated before removal. The server validates the resulting definition.");
                        if ui.button("Keep this item").clicked() { self.removing = false; }
                    } else if let Some(json) = &mut self.json {
                        if self.kind == Kind::Definition {
                            ui.weak("Replace the complete working definition. Keep credentials and private keys out of this document.");
                            ui.weak("Direct edits to inferred or approved entries mark them as manual unless you explicitly change their origin.");
                        }
                        ui.add(TextEdit::multiline(json).code_editor().desired_width(f32::INFINITY).desired_rows(16));
                    } else { self.fields(ui, data); }
                });
            });
        ui.separator();
        ui.add_enabled_ui(editable, |ui| field(ui, "Change reason", &mut self.reason));
        match data.state {
            SaveState::Sending => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Saving revision…");
                });
            }
            SaveState::Uncertain(id) => {
                ui.weak(format!(
                    "Delivery uncertain. Reconcile the original request {id}."
                ));
                ui.horizontal(|ui| {
                    if ui.add(primary(ui, "Reconcile request")).clicked() {
                        result = Some(EditorAction::Reconcile);
                    }
                    if ui.button("Close draft").clicked() {
                        result = Some(EditorAction::Cancel);
                    }
                });
            }
            SaveState::Ready => {
                if let Some(reason) = data.denial {
                    ui.weak(reason);
                }
                ui.horizontal(|ui| {
                    let button = if self.removing {
                        Button::new(
                            egui::RichText::new("Confirm removal")
                                .color(ui.visuals().error_fg_color),
                        )
                    } else {
                        primary(ui, "Save revision")
                    };
                    if ui
                        .add_enabled(!stale && data.denial.is_none(), button)
                        .clicked()
                    {
                        match self.prepare() {
                            Ok(payload) => {
                                self.error = None;
                                result = Some(EditorAction::Save(Box::new(payload)));
                            }
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        result = Some(EditorAction::Cancel);
                    }
                });
            }
        }
        result
    }

    fn tabs(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.selectable_label(self.json.is_none(), "Fields").clicked() && self.json.is_some() {
                match self.parsed() {
                    Ok(draft) => {
                        self.draft = draft;
                        self.json = None;
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if ui.selectable_label(self.json.is_some(), "JSON").clicked() && self.json.is_none() {
                self.raw();
            }
            if self.key.is_some() && ui.button("Remove…").clicked() {
                self.removing = true;
            }
        });
    }

    fn fields(&mut self, ui: &mut Ui, data: &FormData<'_>) {
        let i = self.index;
        let d = &mut self.draft;
        let editable = self.key.is_none();
        let common = |ui: &mut Ui, key: &mut String, name: &mut String| {
            ui.add_enabled_ui(editable, |ui| field(ui, "Key", key));
            field(ui, "Name", name);
        };
        match self.kind {
            Kind::Host => {
                let item = &mut d.hosts[i];
                common(ui, &mut item.key, &mut item.name);
                let previous = item.binding.clone();
                select(
                    ui,
                    "Host binding",
                    &mut item.binding,
                    data.bindings.iter().map(|b| b.key.as_str()),
                    "Unbound",
                );
                if let Some(binding) = data.bindings.iter().find(|b| b.key == item.binding) {
                    if previous != item.binding {
                        item.platform.clone_from(&binding.platform);
                        item.architecture.clone_from(&binding.architecture);
                        item.transport = binding.transport;
                    }
                    ui.weak(format!(
                        "{} • {} commands • {} origins",
                        binding.name,
                        binding.commands.len(),
                        binding.origins.len()
                    ));
                } else {
                    ui.weak("An authorized local or SSH binding is required before this Host can run work.");
                }
                choice(ui, "Transport", &mut item.transport, Transport::ALL);
                field(ui, "Platform", &mut item.platform);
                field(ui, "Architecture", &mut item.architecture);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut item.test, "Test");
                    ui.checkbox(&mut item.build, "Build");
                    ui.checkbox(&mut item.disabled, "Disabled");
                    number(ui, "Parallel jobs", &mut item.parallelism, 0);
                });
                quantities(ui, "Capacity", &mut item.capacity, &mut self.scratch[0]);
                labels(ui, &mut item.labels, &mut self.scratch[1]);
                multiline(ui, "Notes", &mut item.notes, 2);
            }
            Kind::Resource => {
                let item = &mut d.resources[i];
                common(ui, &mut item.key, &mut item.name);
                field(ui, "Kind", &mut item.kind);
                field(ui, "Unit", &mut item.unit);
                number(ui, "Capacity", &mut item.capacity, 0);
                multiple(
                    ui,
                    "Hosts",
                    &mut item.hosts,
                    d.hosts.iter().map(|v| v.key.as_str()),
                );
                ui.weak("No restriction makes the resource available on any Host.");
                ui.checkbox(&mut item.disabled, "Disabled");
                multiline(ui, "Notes", &mut item.notes, 2);
            }
            Kind::Dimension => {
                let item = &mut d.dimensions[i];
                common(ui, &mut item.key, &mut item.name);
                strings(ui, "Values", &mut item.values);
            }
            Kind::Matrix => {
                let item = &mut d.matrices[i];
                common(ui, &mut item.key, &mut item.name);
                field(ui, "Purpose", &mut item.description);
                if data.current.definition.matrices.is_empty() && !d.cases.is_empty() {
                    ui.colored_label(ui.visuals().warn_fg_color,
                        "The first matrix limits future runs to ticked requirements. Existing test cases stay in this Target.");
                }
                self.matrix_fields(ui);
            }
            Kind::Exclusion => {
                let item = &mut d.exclusions[i];
                ui.add_enabled_ui(editable, |ui| field(ui, "Key", &mut item.key));
                field(ui, "Reason", &mut item.reason);
                filters(ui, &mut item.when, &d.dimensions);
                ui.checkbox(&mut item.invalid, "Invalid combination");
            }
            Kind::Action => {
                let item = &mut d.actions[i];
                common(ui, &mut item.key, &mut item.name);
                multiline(ui, "Description", &mut item.description, 3);
                field(ui, "Precondition", &mut item.precondition);
                choice(ui, "Origin", &mut item.origin, Origin::ALL);
                field(ui, "Source", &mut item.source);
            }
            Kind::Behavior => {
                let item = &mut d.behaviors[i];
                common(ui, &mut item.key, &mut item.name);
                select(
                    ui,
                    "Operation",
                    &mut item.action,
                    d.actions.iter().map(|v| v.key.as_str()),
                    "Choose an operation",
                );
                multiline(ui, "Description", &mut item.description, 2);
                choice(
                    ui,
                    "Expected behavior",
                    &mut item.expectation,
                    Expectation::ALL,
                );
                ui.checkbox(&mut item.critical, "Critical");
                filters(ui, &mut item.when, &d.dimensions);
                ui.strong("Assertion");
                let check = &mut item.check;
                choice(ui, "Observe", &mut check.field, Field::ALL);
                choice(ui, "Compare", &mut check.comparison, Comparison::ALL);
                field(ui, "Value", &mut check.value);
                if check.field == Field::Json {
                    field(ui, "JSON pointer", &mut check.pointer);
                }
                if check.field == Field::Grade || !check.judge.is_empty() {
                    select(
                        ui,
                        "Judge",
                        &mut check.judge,
                        d.agents
                            .iter()
                            .filter(|a| a.role == AgentRole::Judge)
                            .map(|v| v.key.as_str()),
                        "Choose a judge",
                    );
                    multiline(ui, "Rubric", &mut check.rubric, 3);
                }
                choice(ui, "Origin", &mut item.origin, Origin::ALL);
                field(ui, "Source", &mut item.source);
            }
            Kind::Case => {
                let item = &mut d.cases[i];
                common(ui, &mut item.key, &mut item.name);
                case::case(ui, d, i, &mut self.scratch, data.bindings);
            }
            Kind::Campaign => {
                let item = &mut d.campaigns[i];
                common(ui, &mut item.key, &mut item.name);
                multiline(ui, "Description", &mut item.description, 2);
                choice(ui, "Coverage", &mut item.policy, Coverage::ALL);
                ui.weak("Leave a selector empty to include all matching work.");
                multiple(
                    ui,
                    "Test cases",
                    &mut item.cases,
                    d.cases.iter().map(|c| c.key.as_str()),
                );
                multiple(
                    ui,
                    "Expected behaviors",
                    &mut item.behaviors,
                    d.behaviors.iter().map(|b| b.key.as_str()),
                );
                filters(ui, &mut item.when, &d.dimensions);
                ui.checkbox(&mut item.retired, "Retired");
            }
            Kind::Agent => {
                let item = &mut d.agents[i];
                common(ui, &mut item.key, &mut item.name);
                choice(ui, "Role", &mut item.role, AgentRole::ALL);
                choice(ui, "Provider", &mut item.provider, Provider::ALL);
                if let Some(provider) = data
                    .providers
                    .iter()
                    .find(|p| p.provider == item.provider && p.available)
                {
                    select(
                        ui,
                        "Model",
                        &mut item.model,
                        provider.models.iter().map(|m| m.id.as_str()),
                        "Choose a model",
                    );
                    if let Some(model) = provider.models.iter().find(|m| m.id == item.model) {
                        select(
                            ui,
                            "Reasoning effort",
                            &mut item.effort,
                            model.efforts.iter().map(String::as_str),
                            "Provider default",
                        );
                        if !item.effort.is_empty() && !model.efforts.contains(&item.effort) {
                            ui.colored_label(ui.visuals().warn_fg_color, "This model does not list the selected effort. Choose a supported value.");
                        }
                    } else {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Requested model unavailable. Choose a model from this provider.",
                        );
                    }
                } else {
                    ui.weak(
                        "Provider catalog unavailable. You can still edit the requested settings.",
                    );
                    field(ui, "Model", &mut item.model);
                    field(ui, "Reasoning effort", &mut item.effort);
                }
                multiline(ui, "Instructions", &mut item.instructions, 4);
                ui.checkbox(&mut item.disabled, "Disabled");
            }
            Kind::Program => {
                let item = &mut d.programs[i];
                common(ui, &mut item.key, &mut item.name);
                ui.label(format!("{}   /   Derived from {}", item.kind, item.parent));
                ui.checkbox(&mut item.active, "Use for future plans");
                ui.label("Program configuration");
                ui.add(
                    TextEdit::multiline(&mut item.content)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(10),
                );
            }
            Kind::Definition => unreachable!("The entire definition is always JSON"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uncertain_delivery_only_offers_reconciliation_of_the_original_draft() {
        let context = Context::default();
        let current = TargetDetail::default();
        let mut editor = Editor::create(&current, Kind::Action);
        let draft = editor.draft.clone();
        let data = FormData {
            bindings: &[],
            providers: &[],
            current: &current,
            denial: None,
            state: SaveState::Uncertain(uuid::Uuid::new_v4()),
            error: None,
        };
        let mut frame = context.run_ui(Default::default(), |ui| {
            assert!(editor.content(ui, &data).is_none());
        });
        let labels: Vec<_> = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&"Reconcile request"));
        assert!(!labels.contains(&"Save revision"));
        assert_eq!(editor.draft, draft);
        frame.textures_delta.clear();
    }

    #[test]
    fn rendering_fields_preserves_drafts_and_never_implies_submission() {
        let context = Context::default();
        let current = TargetDetail::default();
        let data = FormData {
            bindings: &[],
            providers: &[],
            current: &current,
            denial: None,
            state: SaveState::Ready,
            error: None,
        };
        for kind in [
            Kind::Host,
            Kind::Resource,
            Kind::Action,
            Kind::Behavior,
            Kind::Dimension,
            Kind::Matrix,
            Kind::Exclusion,
            Kind::Case,
            Kind::Campaign,
            Kind::Agent,
            Kind::Program,
            Kind::Definition,
        ] {
            let mut editor = Editor::create(&current, kind);
            let draft = editor.draft.clone();
            context
                .run_ui(Default::default(), |ui| {
                    assert!(editor.show(ui.ctx(), &data).is_none());
                })
                .textures_delta
                .clear();
            assert_eq!(editor.draft, draft);
        }
    }
}
