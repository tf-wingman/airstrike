//! Shared labeled input controls for the native forms and launch preview.
use airstrike_model::{Dimension, Filters, Labels, Quantities};
use eframe::egui::{self, ComboBox, DragValue, RichText, TextEdit, Ui};
use std::{collections::BTreeMap, fmt::Display};

/// Translate the schema prefix for display and retain the exact key.
pub(crate) fn column_reference(id: &str) -> String {
    match id.split_once(':') {
        Some(("action", key)) => format!("Operation · {key}"),
        Some(("behavior", key)) => format!("Expected behavior · {key}"),
        _ => id.to_owned(),
    }
}

pub fn field(ui: &mut Ui, title: &str, text: &mut String) {
    ui.horizontal(|ui| {
        let name = ui
            .allocate_ui_with_layout(
                egui::vec2(137., 28.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(137.);
                    ui.label(title)
                },
            )
            .inner;
        ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY))
            .labelled_by(name.id);
    });
}

pub fn multiline(ui: &mut Ui, title: &str, text: &mut String, rows: usize) {
    let label = ui.label(title);
    ui.add(
        TextEdit::multiline(text)
            .desired_width(f32::INFINITY)
            .desired_rows(rows),
    )
    .labelled_by(label.id);
}

pub fn number(ui: &mut Ui, title: &str, n: &mut u32, min: u32) {
    ui.horizontal(|ui| {
        let label = ui.label(title);
        ui.add(DragValue::new(n).range(min..=u32::MAX))
            .labelled_by(label.id);
    });
}

pub fn choice<T: Copy + PartialEq + Display>(
    ui: &mut Ui,
    title: &str,
    value: &mut T,
    choices: &[T],
) {
    ui.horizontal(|ui| {
        let label = ui.label(title);
        ComboBox::from_id_salt(title)
            .selected_text(value.to_string().replace('_', " "))
            .width(178.)
            .show_ui(ui, |ui| {
                for &item in choices {
                    ui.selectable_value(value, item, item.to_string().replace('_', " "));
                }
            })
            .response
            .labelled_by(label.id);
    });
}

pub fn select<'a>(
    ui: &mut Ui,
    title: &str,
    value: &mut String,
    options: impl IntoIterator<Item = &'a str>,
    empty: &str,
) {
    ui.horizontal(|ui| {
        let label = ui.label(title);
        ComboBox::from_id_salt(title)
            .selected_text(if value.is_empty() { empty } else { &*value })
            .truncate()
            .width(ui.available_width().clamp(124., 330.))
            .show_ui(ui, |ui| {
                ui.selectable_value(value, String::new(), empty);
                for option in options {
                    ui.selectable_value(value, option.to_owned(), option);
                }
            })
            .response
            .labelled_by(label.id);
    });
}

pub fn multiple<'a>(
    ui: &mut Ui,
    title: &str,
    selected: &mut Vec<String>,
    options: impl IntoIterator<Item = &'a str>,
) {
    let mut options: Vec<_> = options.into_iter().collect();
    let missing: Vec<_> = selected
        .iter()
        .filter(|v| !options.contains(&v.as_str()))
        .cloned()
        .collect();
    options.extend(missing.iter().map(String::as_str));
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).weak());
        if options.is_empty() {
            ui.weak("None available");
        }
        for option in options {
            let mut checked = selected.iter().any(|item| item == option);
            if ui.checkbox(&mut checked, option).changed() {
                if checked {
                    selected.push(option.to_string());
                } else {
                    selected.retain(|item| item != option);
                }
            }
        }
    });
}

pub fn filters(ui: &mut Ui, selected: &mut Filters, dimensions: &[Dimension]) {
    if dimensions.is_empty() && selected.is_empty() {
        return;
    }
    ui.strong("Configuration filters");
    ui.weak("Leave a parameter empty to include all its values.");
    for dimension in dimensions {
        let mut selection = selected.get(&dimension.key).cloned().unwrap_or_default();
        multiple(
            ui,
            &dimension.key,
            &mut selection,
            dimension.values.iter().map(String::as_str),
        );
        if !selection.is_empty() {
            selected.insert(dimension.key.clone(), selection);
        } else if selected
            .get(&dimension.key)
            .is_some_and(|old| !old.is_empty())
        {
            selected.remove(&dimension.key);
        }
    }
    selected.retain(|key, values| {
        let empty = values.is_empty();
        if !dimensions.iter().any(|dim| dim.key == *key) {
            multiple(ui, &format!("{key} (missing)"), values, []);
        }
        empty || !values.is_empty()
    });
}

pub fn strings(ui: &mut Ui, title: &str, entries: &mut Vec<String>) {
    ui.horizontal(|ui| {
        ui.label(title);
        if ui.button("+ Add").clicked() {
            entries.push(String::new());
        }
    });
    let mut remove = None;
    for (index, text) in entries.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let label = ui.label(format!("{title} {}", index + 1));
            ui.add(TextEdit::singleline(text).desired_width(240.))
                .labelled_by(label.id);
            if ui.button("Remove").clicked() {
                remove = Some(index)
            }
        });
    }
    if let Some(index) = remove {
        entries.remove(index);
    }
}

fn pairs<T: Default>(
    ui: &mut Ui,
    title: &str,
    entries: &mut BTreeMap<String, T>,
    scratch: &mut String,
    mut edit_value: impl FnMut(&mut Ui, &mut T),
) {
    ui.horizontal(|ui| {
        let name = ui.label(title);
        ui.add(
            TextEdit::singleline(scratch)
                .hint_text("New key")
                .desired_width(140.),
        )
        .labelled_by(name.id);
        let key = scratch.trim();
        if ui
            .add_enabled(
                !key.is_empty() && !entries.contains_key(key),
                egui::Button::new("Add key"),
            )
            .clicked()
        {
            entries.insert(key.to_owned(), T::default());
            scratch.clear();
        }
    });
    entries.retain(|name, value| {
        ui.horizontal(|ui| {
            ui.label(name);
            edit_value(ui, value);
            !ui.button("Remove").clicked()
        })
        .inner
    });
}

pub fn labels(ui: &mut Ui, entries: &mut Labels, scratch: &mut String) {
    pairs(ui, "Capabilities", entries, scratch, |ui, value| {
        ui.text_edit_singleline(value);
    });
}

pub fn quantities(ui: &mut Ui, title: &str, entries: &mut Quantities, scratch: &mut String) {
    pairs(ui, title, entries, scratch, |ui, value| {
        ui.add(DragValue::new(value));
    });
}
