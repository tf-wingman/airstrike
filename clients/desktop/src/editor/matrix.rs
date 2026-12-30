//! The matrix form edits references. Reusing a parameter or operation never
//! changes the Target-wide definition used by a different table.
use super::Editor;
use airstrike_model::{
    CellIntent, Definition, Dimension, Filters, Labels, ProductIntent, SpecMatrix,
};
use airstrike_sdk::{column_label, generate_product, generate_variants};
use eframe::egui::{self, Ui};
use std::collections::BTreeSet;

fn compatible(dimensions: &[String], values: &Filters, row: &Labels) -> bool {
    row.len() == dimensions.len()
        && dimensions.iter().all(|key| {
            row.get(key)
                .is_some_and(|v| values.get(key).is_none_or(|allow| allow.contains(v)))
        })
}

// An empty update means "Use all values", which follows future additions to
// the shared parameter. Ticking every value individually pins today's list.
fn choose_values(ui: &mut Ui, dim: &Dimension, values: &Filters) -> Option<Vec<String>> {
    let subset = values.get(&dim.key);
    let mut selected: BTreeSet<_> = subset.unwrap_or(&dim.values).iter().collect();
    let mut update = None;
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "{}  {}/{}",
            dim.name,
            selected.len(),
            dim.values.len()
        ));
        for value in &dim.values {
            let mut checked = selected.contains(value);
            if ui
                .add_enabled(
                    selected.len() > 1 || !checked,
                    egui::Checkbox::new(&mut checked, value),
                )
                .changed()
            {
                if checked {
                    selected.insert(value);
                } else {
                    selected.remove(value);
                }
                update = Some(
                    dim.values
                        .iter()
                        .filter(|v| selected.contains(*v))
                        .cloned()
                        .collect(),
                );
            }
        }
        if subset.is_some() && ui.small_button("Use all values").clicked() {
            update = Some(Vec::new());
        }
    });
    update
}

// Keep the last usable selection if the edit exceeds the generation budget.
// Narrowing a subset leaves incompatible rows in the draft pending review.
fn update_variants(
    definition: &mut Definition,
    index: usize,
    change: Option<(String, Vec<String>)>,
    mode: &str,
) -> Result<usize, String> {
    let key = definition.matrices[index].key.clone();
    if key.is_empty() || definition.matrices.iter().filter(|v| v.key == key).count() != 1 {
        return Err("Choose a unique matrix key first.".into());
    }
    let matrix = &mut definition.matrices[index];
    let before = matrix.values.clone();
    let handpicked = change.is_some() && !matrix.variants.is_empty();
    if let Some((dim, selected)) = change {
        if selected.is_empty() {
            matrix.values.remove(&dim);
        } else {
            matrix.values.insert(dim, selected);
        }
    }
    let default = match mode {
        "required" => Some(CellIntent::Required),
        "undecided" => None,
        _ => Some(CellIntent::Off),
    };
    let result = if matrix.product.is_some() {
        // Keep out-of-domain decisions visible until the user explicitly prunes them.
        definition.matrices[index]
            .totals(definition)
            .map(|t| t.rows as usize)
    } else if handpicked {
        generate_variants(definition, &key, default)
    } else {
        generate_product(definition, &key, default)
    };
    if result.is_err() {
        definition.matrices[index].values = before;
    }
    result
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
    if let Some(p) = &m.product {
        removed.1 += p.columns.keys().filter(|k| !columns.contains(k)).count();
        for (config, cells) in &p.overrides {
            if !compatible(&m.dimensions, &m.values, config) {
                removed.0 += 1;
                removed.1 += cells.len();
            } else {
                removed.1 += cells.keys().filter(|k| !columns.contains(k)).count();
            }
        }
    }
    removed
}

fn prune(m: &mut SpecMatrix) {
    let columns: BTreeSet<_> = m.columns.iter().collect();
    if let Some(p) = &mut m.product {
        p.columns.retain(|key, _| columns.contains(key));
        p.overrides.retain(|config, cells| {
            cells.retain(|key, _| columns.contains(key));
            !cells.is_empty() && compatible(&m.dimensions, &m.values, config)
        });
    }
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
        .on_hover_text(crate::inputs::column_reference(id))
        .on_disabled_hover_text("Choose the whole operation or its individual expected behaviors.");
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
        let mut change = None;
        ui.separator();
        ui.strong("Parameters");
        if d.dimensions.is_empty() {
            ui.weak("Use Edit rules to add shared parameters, or generate one base configuration without parameters.");
        } else {
            ui.horizontal_wrapped(|ui| {
                for dim in &d.dimensions {
                    if m.profiles.iter().any(|p| p.when.contains_key(&dim.key)) {
                        let mut selected = true;
                        ui.add_enabled(false, egui::Checkbox::new(&mut selected, &dim.name))
                            .on_disabled_hover_text(
                                "This parameter is used by the matrix profiles.",
                            );
                    } else {
                        include(ui, &mut m.dimensions, &dim.key, &dim.name, false);
                    }
                }
            });
            m.values.retain(|key, _| m.dimensions.contains(key));
            if !m.dimensions.is_empty() {
                ui.collapsing("Parameter values", |ui| {
                    ui.weak("Changing values adds supported combinations to this draft.");
                    for key in &m.dimensions {
                        let Some(dim) = d.dimensions.iter().find(|v| v.key == *key) else {
                            continue;
                        };
                        if let Some(values) = choose_values(ui, dim, &m.values) {
                            change = Some((key.clone(), values));
                        }
                    }
                });
                let dimensions = m.dimensions.clone();
                order(ui, "Parameter order", &mut m.dimensions, &dimensions);
            }
        }
        if change.is_some() {
            self.scratch[1].clear();
            self.error = None;
            match update_variants(d, i, change, &self.scratch[0]) {
                Ok(n) if d.matrices[i].product.is_none() => {
                    self.scratch[1] = format!("Supported configurations added   {n}")
                }
                Ok(_) => (),
                Err(message) => self.error = Some(message),
            }
        }

        let m = &mut d.matrices[i];
        ui.separator();
        ui.strong("Requirement columns");
        if d.actions.is_empty() {
            ui.weak("Add shared operations and expected behaviors under Edit rules.");
        } else {
            ui.weak("Choose an operation to group all its expected behaviors, or expand it to select individual ones.");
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
                            ui.collapsing(
                                format!("Expected behaviors ({})", behaviors.len()),
                                |ui| {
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
                                },
                            );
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
                    "This selection excludes {rows} existing rows and {cells} saved cell decisions."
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
        if let Some(product) = &mut m.product {
            ui.horizontal_wrapped(|ui| {
                ui.label("All combinations · default");
                ui.selectable_value(&mut product.default, ProductIntent::Off, "Unticked");
                ui.selectable_value(&mut product.default, ProductIntent::Required, "Ticked");
                ui.selectable_value(&mut product.default, ProductIntent::Undecided, "Undecided");
            });
            ui.weak("Changing the default affects all inherited cells. Column defaults and individual decisions take precedence.");
            let m = &d.matrices[i];
            match m.totals(d) {
                Ok(t) => {
                    ui.label(format!(
                        "{} configurations · {} required · {} undecided",
                        t.rows, t.required, t.undecided
                    ));
                }
                Err(reason) => {
                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                }
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Configurations   {}", m.variants.len()));
            ui.separator();
            ui.label("New cells");
            let mode = &mut self.scratch[0];
            ui.selectable_value(mode, String::new(), "Unticked");
            ui.selectable_value(mode, "required".into(), "Ticked");
            ui.selectable_value(mode, "undecided".into(), "Undecided");
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Use all combinations").clicked() {
                self.scratch[1] = match update_variants(d, i, None, &self.scratch[0]) {
                    Ok(0) => "Converted existing configurations.".into(),
                    Ok(n) => format!("Configurations added to draft   {n}"),
                    Err(message) => message,
                };
            }
            ui.label(&self.scratch[1]);
        });
        ui.weak("Use all combinations to include future parameter values. Existing decisions are preserved.");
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
    fn products_start_compact_and_require_review_before_discarding_overrides() {
        let detail = sample();
        let new = Editor::create(&detail, Kind::Matrix);
        assert_eq!(
            new.draft.matrices[1].product.as_ref().unwrap().default,
            ProductIntent::Undecided
        );
        let mut editor = Editor::existing(&detail, Kind::Matrix, "post").unwrap();
        let d = &mut editor.draft;
        update_variants(d, 0, None, "required").unwrap();
        assert!(d.matrices[0].variants.is_empty());
        assert_eq!(d.matrices[0].totals(d).unwrap().rows, 2);
        update_variants(d, 0, Some(("role".into(), vec!["admin".into()])), "").unwrap();
        assert_eq!(incompatible(&d.matrices[0]), (1, 1));
        assert!(editor.prepare().is_err());
        prune(&mut editor.draft.matrices[0]);
        let saved = editor.prepare().unwrap().definition;
        let totals = saved.matrices[0].totals(&saved).unwrap();
        assert_eq!((totals.rows, totals.required, totals.undecided), (1, 1, 1));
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
    fn clicking_all_values_generates_only_supported_rows_and_keeps_existing_ticks() {
        use crate::app::testing::click;
        let mut detail = sample();
        let dimension = &mut detail.definition.dimensions[0];
        dimension.name = "Role".into();
        dimension.values.push("guest".into());
        let matrix = &mut detail.definition.matrices[0];
        matrix.values.insert("role".into(), vec!["user".into()]);
        matrix.variants.truncate(1);
        matrix.profiles = serde_json::from_value(json!([
            {"name":"Supported", "when":{"role":["user","admin"]}}
        ]))
        .unwrap();
        let mut editor = Editor::existing(&detail, Kind::Matrix, "post").unwrap();
        let ctx = egui::Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        click(&ctx, "Parameter values", |ui| editor.matrix_fields(ui));
        click(&ctx, "Use all values", |ui| editor.matrix_fields(ui));
        let body = editor.prepare().unwrap();
        let matrix = &body.definition.matrices[0];
        assert!(matrix.values.is_empty());
        assert_eq!(matrix.profiles, detail.definition.matrices[0].profiles);
        assert_eq!(matrix.variants.len(), 2);
        assert_eq!(
            matrix.variants[0],
            detail.definition.matrices[0].variants[0]
        );
        assert_eq!(matrix.variants[1].config["role"], "admin");
        assert_eq!(matrix.variants[1].cells.len(), 2);
        assert!(
            matrix.variants[1]
                .cells
                .values()
                .all(|&v| v == CellIntent::Off)
        );

        // A hand-written row in the JSON tab obeys the same profiles.
        let mut raw = serde_json::to_value(matrix).unwrap();
        raw["variants"][1]["config"]["role"] = json!("guest");
        editor.json = Some(raw.to_string());
        assert!(
            editor
                .prepare()
                .unwrap_err()
                .to_string()
                .contains("configuration falls outside the supported matrix profiles")
        );
    }

    #[test]
    fn failed_generation_does_not_keep_the_new_selection() {
        let mut definition = sample().definition;
        let before = definition.clone();
        let unsupported = Some(("role".into(), vec!["typo".into()]));
        assert!(update_variants(&mut definition, 0, unsupported, "").is_err());
        assert_eq!(definition, before);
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
                .contains("Disable active test cases")
        );
        editor.draft.cases[0].disabled = true;
        let saved = editor.prepare().unwrap().definition;
        assert!(saved.matrices.is_empty());
        assert_eq!(editor.saved_matrix_key(&saved), None);
    }
}
