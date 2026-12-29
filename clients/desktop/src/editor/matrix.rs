//! The matrix form edits references. Reusing a dimension or action never
//! changes the Target-wide definition used by a different table.
use super::Editor;
use crate::inputs::multiple;
use airstrike_model::{CellIntent, Labels, SpecMatrix};
use airstrike_sdk::{column_label, generate_variants};
use eframe::egui::{self, Ui};
use std::collections::BTreeSet;

fn compatible(dimensions: &[String], values: &airstrike_model::Filters, row: &Labels) -> bool {
    row.len() == dimensions.len()
        && dimensions.iter().all(|key| {
            row.get(key)
                .is_some_and(|v| values.get(key).is_none_or(|allow| allow.contains(v)))
        })
}

// Require an explicit draft edit before dropping any saved row or decision.
pub(super) fn incompatible(m: &SpecMatrix) -> (usize, usize) {
    let columns: BTreeSet<_> = m.columns.iter().collect();
    let mut removed = (0, 0);
    for row in &m.variants {
        if !compatible(&m.dimensions, &m.values, &row.config) {
            removed.0 += 1;
            removed.1 += row.cells.len();
        } else {
            removed.1 += row.cells.keys().filter(|k| !columns.contains(k)).count();
        }
    }
    removed
}

fn prune(m: &mut SpecMatrix) {
    let columns: BTreeSet<_> = m.columns.iter().collect();
    m.variants.retain_mut(|row| {
        row.cells.retain(|key, _| columns.contains(key));
        compatible(&m.dimensions, &m.values, &row.config)
    });
}

fn include(ui: &mut Ui, list: &mut Vec<String>, id: &str, label: &str, blocked: bool) {
    let mut selected = list.iter().any(|key| key == id);
    let response = ui.add_enabled(
        !blocked || selected,
        egui::Checkbox::new(&mut selected, label),
    );
    if response.changed() {
        if selected {
            list.push(id.to_owned());
        } else {
            list.retain(|item| item != id);
        }
    }
    response
        .on_hover_text(id)
        .on_disabled_hover_text("Choose the whole action or its individual behaviors.");
}

// A column's identity is independent of its position.
fn order(ui: &mut Ui, title: &str, keys: &mut [String], labels: &[String]) {
    if keys.len() < 2 {
        return;
    }
    ui.collapsing(title, |ui| {
        for (index, name) in labels.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}.", index + 1));
                if ui
                    .add_enabled(index > 0, egui::Button::new("Earlier"))
                    .clicked()
                {
                    keys.swap(index, index - 1);
                }
                if ui
                    .add_enabled(index + 1 < keys.len(), egui::Button::new("Later"))
                    .clicked()
                {
                    keys.swap(index, index + 1);
                }
                ui.label(name);
            });
        }
    });
}

impl Editor {
    /// Use the submitted entry, including edits made in the JSON view. On
    /// removal, fall back to the next table or the first one still present.
    pub(crate) fn saved_matrix_key(&self, saved: &airstrike_model::Definition) -> Option<String> {
        if self.kind != super::Kind::Matrix {
            return None;
        }
        saved
            .matrices
            .get(self.index)
            .or_else(|| saved.matrices.first())
            .map(|m| m.key.clone())
    }

    pub(super) fn matrix_fields(&mut self, ui: &mut Ui) {
        let d = &mut self.draft;
        let i = self.index;
        let labels: Vec<_> = d.matrices[i]
            .columns
            .iter()
            .map(|c| column_label(d, c))
            .collect();
        let m = &mut d.matrices[i];
        ui.separator();
        ui.strong("Dimensions");
        if d.dimensions.is_empty() {
            ui.weak("Use Edit rules to add shared dimensions. Without any dimensions, generate one base variant.");
        } else {
            ui.horizontal_wrapped(|ui| {
                for dim in &d.dimensions {
                    include(ui, &mut m.dimensions, &dim.key, &dim.name, false);
                }
            });
            m.values.retain(|key, _| m.dimensions.contains(key));
            if !m.dimensions.is_empty() {
                ui.collapsing("Limit dimension values", |ui| {
                    ui.weak("Leave a dimension empty to include all its values.");
                    for key in &m.dimensions {
                        let Some(dim) = d.dimensions.iter().find(|v| v.key == *key) else {
                            continue;
                        };
                        let mut selection = m.values.get(key).cloned().unwrap_or_default();
                        multiple(
                            ui,
                            &dim.name,
                            &mut selection,
                            dim.values.iter().map(String::as_str),
                        );
                        if selection.is_empty() {
                            m.values.remove(key);
                        } else {
                            m.values.insert(key.clone(), selection);
                        }
                    }
                });
                let dimensions = m.dimensions.clone();
                order(ui, "Dimension order", &mut m.dimensions, &dimensions);
            }
        }

        ui.separator();
        ui.strong("Requirement columns");
        if d.actions.is_empty() {
            ui.weak("Add shared actions and behaviors under Edit rules.");
        } else {
            ui.weak("Choose an action to group its checks, or expand it to select individual behaviors.");
            for action in &d.actions {
                let key = format!("action:{}", action.key);
                let behaviors: Vec<_> = d
                    .behaviors
                    .iter()
                    .filter(|b| b.action == action.key)
                    .collect();
                let partial = behaviors
                    .iter()
                    .any(|b| m.columns.contains(&format!("behavior:{}", b.key)));
                ui.push_id(&key, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        include(ui, &mut m.columns, &key, &action.name, partial);
                        if !behaviors.is_empty() {
                            ui.collapsing(format!("Behaviors ({})", behaviors.len()), |ui| {
                                let grouped = m.columns.contains(&key);
                                for b in behaviors {
                                    include(
                                        ui,
                                        &mut m.columns,
                                        &format!("behavior:{}", b.key),
                                        &b.name,
                                        grouped,
                                    );
                                }
                            });
                        }
                    });
                });
            }
            if labels.len() == m.columns.len() {
                order(ui, "Requirement order", &mut m.columns, &labels);
            }
        }
        ui.separator();
        let (rows, cells) = incompatible(m);
        if rows != 0 || cells != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "The new columns exclude {rows} existing rows and {cells} saved cell decisions."
                ),
            );
            if ui
                .button("Remove incompatible entries from draft")
                .clicked()
            {
                prune(m);
            }
            return;
        }
        let key = m.key.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Variants   {}", m.variants.len()));
            ui.separator();
            ui.label("New cells");
            let mode = &mut self.scratch[0];
            ui.selectable_value(mode, String::new(), "Undecided");
            ui.selectable_value(mode, "required".into(), "Ticked");
            ui.selectable_value(mode, "off".into(), "Unticked");
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Generate variants").clicked() {
                let default = match self.scratch[0].as_str() {
                    "required" => Some(CellIntent::Required),
                    "off" => Some(CellIntent::Off),
                    _ => None,
                };
                self.scratch[1] =
                    if key.is_empty() || d.matrices.iter().filter(|v| v.key == key).count() != 1 {
                        "Choose a unique matrix key first.".into()
                    } else {
                        match generate_variants(d, &key, default) {
                            Ok(0) => "No new valid combinations.".into(),
                            Ok(n) => format!("Added {n} variants to the draft."),
                            Err(message) => message,
                        }
                    };
            }
            ui.label(&self.scratch[1]);
        });
        ui.weak("Generate adds missing combinations and preserves existing ticks. Save the revision to apply changes.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Kind;
    use airstrike_model::{Origin, TargetDetail};
    use serde_json::json;

    fn sample() -> TargetDetail {
        serde_json::from_value(json!({
            "target":{"revision":11},
            "definition":{
                "dimensions":[{"key":"role","values":["user","admin"]}],
                "actions":[{"key":"save"},{"key":"read"}],
                "cases":[{"key":"case"}],
                "matrices":[{"key":"post","name":"Publish","dimensions":["role"],"origin":"inferred",
                    "columns":["action:save","action:read"],
                    "variants":[
                        {"config":{"role":"user"},"cells":{"action:save":"off","action:read":"required"}},
                        {"config":{"role":"admin"},"cells":{"action:save":"required"}}
                    ]
                }]
            }
        })).unwrap()
    }

    #[test]
    fn changing_a_subset_keeps_compatible_ticks_and_requires_explicit_pruning() {
        let detail = sample();
        let mut editor = Editor::existing(&detail, Kind::Matrix, "post").unwrap();
        let matrix = &mut editor.draft.matrices[0];
        matrix.values.insert("role".into(), vec!["user".into()]);
        matrix.columns.remove(1);
        assert_eq!(incompatible(matrix), (1, 2));
        assert!(editor.prepare().is_err());
        prune(&mut editor.draft.matrices[0]);
        let body = editor.prepare().unwrap();
        assert_eq!(body.revision, 11);
        let matrix = &body.definition.matrices[0];
        assert_eq!(matrix.variants.len(), 1);
        assert_eq!(matrix.variants[0].cells["action:save"], CellIntent::Off);
        assert_eq!(detail.definition.matrices[0].variants.len(), 2);
    }

    #[test]
    fn copying_a_matrix_creates_an_independent_manual_table() {
        let detail = sample();
        let mut editor = Editor::existing(&detail, Kind::Matrix, "post").unwrap();
        editor.duplicate().unwrap();
        editor.draft.matrices[1].columns.reverse();
        let body = editor.prepare().unwrap();
        let tables = &body.definition.matrices;
        assert_eq!(
            editor.saved_matrix_key(&body.definition).as_deref(),
            Some("post-copy")
        );
        assert_eq!(tables[1].origin, Some(Origin::Manual));
        assert_eq!(tables[0].columns[0], "action:save");
        assert_eq!(tables[1].columns[0], "action:read");
        assert_eq!(tables[1].variants, tables[0].variants);
    }

    #[test]
    fn removing_the_last_matrix_cannot_reactivate_unticked_work() {
        let mut editor = Editor::existing(&sample(), Kind::Matrix, "post").unwrap();
        editor.removing = true;
        assert!(
            editor
                .prepare()
                .unwrap_err()
                .to_string()
                .contains("Disable active cases")
        );
        editor.draft.cases[0].disabled = true;
        let saved = editor.prepare().unwrap().definition;
        assert!(saved.matrices.is_empty());
        assert_eq!(editor.saved_matrix_key(&saved), None);
    }
}
