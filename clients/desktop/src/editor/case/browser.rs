//! Edit the declarative browser worker protocol. The desktop never launches
//! a browser or reads a local upload. Unknown forms remain editable as JSON.
use crate::inputs::{choice, field, multiline};
use airstrike_model::definition_limits::BROWSER_OPERATIONS;
use eframe::egui::{Button, DragValue, Ui};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;
const OPERATIONS: &[&str] = &[
    "visible", "hidden", "click", "fill", "press", "text", "url", "goto", "media", "upload",
];
const SELECTORS: &[&str] = &["CSS", "role", "label", "text", "placeholder", "test_id"];

fn has_locator(op: &str) -> bool {
    !matches!(op, "url" | "goto")
}

fn change_operation(data: &mut Fields, op: &str) {
    data.retain(|key, _| {
        matches!(key.as_str(), "id" | "timeout_ms")
            || (has_locator(op) && matches!(key.as_str(), "selector" | "nth"))
    });
    data.insert("op".into(), json!(op));
    if has_locator(op) && op != "press" {
        data.entry("selector").or_insert(json!(""));
    }
    if matches!(op, "fill" | "text" | "url") {
        data.insert("value".into(), json!(""));
    }
}

fn text(ui: &mut Ui, data: &mut Fields, key: &str, title: &str, optional: bool) {
    let original = data.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut edited = original.to_owned();
    if key == "value" && data.get("op").and_then(Value::as_str) == Some("fill") {
        multiline(ui, title, &mut edited, 2);
    } else {
        field(ui, title, &mut edited);
    }
    if edited != original {
        if optional && edited.is_empty() {
            data.remove(key);
        } else {
            data.insert(key.into(), Value::String(edited));
        }
    }
}

fn optional_number(ui: &mut Ui, data: &mut Fields, key: &str, label: &str, default: u64, max: u64) {
    let old = data.get(key).and_then(Value::as_u64);
    let mut active = old.is_some();
    if ui.checkbox(&mut active, label).changed() {
        if !active {
            data.remove(key);
            return;
        }
        data.insert(key.into(), json!(default));
    }
    if active {
        let mut value = old.unwrap_or(default);
        let min = if key == "nth" { 0 } else { 1 };
        if ui
            .add(DragValue::new(&mut value).range(min..=max))
            .changed()
        {
            data.insert(key.into(), json!(value));
        }
    }
}

fn locator(ui: &mut Ui, data: &mut Fields, optional: bool) {
    if optional {
        let mut targeted = data.contains_key("selector");
        if ui
            .checkbox(&mut targeted, "Press on a specific element")
            .changed()
        {
            if targeted {
                data.insert("selector".into(), json!(""));
            } else {
                data.remove("selector");
                data.remove("nth");
            }
        }
        if !targeted {
            return;
        }
    }
    let previous = match data.get("selector") {
        Some(Value::Object(map)) => SELECTORS
            .iter()
            .copied()
            .find(|kind| map.contains_key(*kind)),
        None | Some(Value::String(_)) => Some("CSS"),
        _ => None,
    };
    let Some(previous) = previous else {
        ui.weak("Use JSON to edit this locator.");
        return;
    };
    let mut kind = previous;
    choice(ui, "Find by", &mut kind, SELECTORS);
    if kind != previous {
        let selector = if kind == "CSS" {
            json!("")
        } else {
            json!({(kind): ""})
        };
        data.insert("selector".into(), selector);
    }
    if kind == "CSS" {
        text(ui, data, "selector", "CSS selector", false);
    } else if let Some(Value::Object(map)) = data.get_mut("selector") {
        text(ui, map, kind, "Match", false);
        if kind == "role" {
            text(ui, map, "name", "Accessible name", true);
        }
    }
}

fn operation(ui: &mut Ui, entry: &mut Value) {
    let current = entry.get("op").and_then(Value::as_str);
    let Some(previous) = OPERATIONS.iter().copied().find(|op| Some(*op) == current) else {
        ui.weak("Use JSON to edit this browser operation.");
        return;
    };
    let Some(data) = entry.as_object_mut() else {
        return;
    };
    let mut op = previous;
    choice(ui, "Operation", &mut op, OPERATIONS);
    if op != previous {
        change_operation(data, op);
    }
    if has_locator(op) {
        locator(ui, data, op == "press");
    }
    match op {
        "goto" => text(ui, data, "url", "Destination URL", false),
        "url" => text(ui, data, "value", "URL contains", false),
        "text" => text(ui, data, "value", "Text contains", false),
        "fill" => {
            text(ui, data, "value", "Fill value", false);
            ui.weak("Use test data only. The definition records this value.");
        }
        "press" => text(ui, data, "key", "Key", false),
        "upload" => {
            text(ui, data, "file", "Staged filename", false);
            ui.weak("Choose a filename staged on the worker by its operator.");
        }
        "media" => {
            ui.weak("Wait for the selected image or video to load.");
        }
        _ => {}
    }
    ui.collapsing("Operation ID, index and timeout", |ui| {
        text(ui, data, "id", "Operation ID", true);
        ui.horizontal_wrapped(|ui| {
            if data.contains_key("selector") {
                optional_number(
                    ui,
                    data,
                    "nth",
                    "Match index (from 0)",
                    0,
                    9_007_199_254_740_991,
                );
            }
            optional_number(ui, data, "timeout_ms", "Timeout (ms)", 5000, 120_000);
        });
    });
}

pub(super) fn operations(ui: &mut Ui, steps: &mut Vec<Value>) {
    ui.strong("Browser operations");
    if steps.is_empty() {
        ui.weak("The worker opens the initial URL first. Add browser interactions and assertions in order.");
    }
    let len = steps.len();
    let mut swap = None;
    let mut remove = None;
    for (index, entry) in steps.iter_mut().enumerate() {
        ui.push_id(("browser", index), |ui| {
            ui.group(|ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Operation {}", index + 1));
                    if ui.add_enabled(index > 0, Button::new("Move up")).clicked() {
                        swap = Some((index, index - 1));
                    }
                    if ui
                        .add_enabled(index + 1 < len, Button::new("Move down"))
                        .clicked()
                    {
                        swap = Some((index, index + 1));
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                operation(ui, entry);
            });
        });
    }
    if let Some((a, b)) = swap {
        steps.swap(a, b);
    }
    if let Some(i) = remove {
        steps.remove(i);
    }
    if ui
        .add_enabled(
            steps.len() < BROWSER_OPERATIONS,
            Button::new("+ Add browser operation"),
        )
        .clicked()
    {
        steps.push(json!({"op": "visible", "selector": ""}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    #[test]
    fn add_operation_creates_a_visible_check_awaiting_a_locator() {
        let ctx = Context::default();
        let mut steps = vec![];
        let mut frame = ctx.run_ui(Default::default(), |ui| operations(ui, &mut steps));
        let point = frame
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == "+ Add browser operation" => {
                    Some(text.pos + text.galley.size() / 2.)
                }
                _ => None,
            })
            .expect("add browser operation button");
        frame.textures_delta.clear();
        for pressed in [true, false] {
            let events = vec![
                Event::PointerMoved(point),
                Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ];
            ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| operations(ui, &mut steps),
            )
            .textures_delta
            .clear();
        }
        assert_eq!(steps, [json!({"op":"visible","selector":""})]);
    }

    #[test]
    fn viewing_operations_preserves_optional_and_unknown_fields() {
        let mut steps = vec![
            json!({"op":"visible","selector":{"role":"button","name":"Save"}}),
            json!({"op":"hidden","selector":{"label":"Loading"}}),
            json!({"op":"click","selector":{"text":"Play"},"timeout_ms":80}),
            json!({"op":"press","key":"Enter"}),
            json!({"op":"fill","selector":{"placeholder":"Query"},"value":"Cats"}),
            json!({"op":"goto","url":"/library"}),
            json!({"op":"url","value":"library"}),
            json!({"op":"text","selector":"h1","value":"Results"}),
            json!({"op":"media","selector":{"test_id":"preview"},"nth":2}),
            json!({"op":"upload","selector":"input","file":"tiny.png"}),
            json!({"op":"future","extra":null}),
        ];
        let original = steps.clone();
        Context::default()
            .run_ui(Default::default(), |ui| operations(ui, &mut steps))
            .textures_delta
            .clear();
        assert_eq!(steps, original);
    }

    #[test]
    fn switching_operations_discards_unrelated_inputs() {
        let mut entry =
            json!({"op":"fill","id":"form","selector":"input","nth":1,"value":"do not forward"});
        change_operation(entry.as_object_mut().unwrap(), "click");
        assert_eq!(
            entry,
            json!({"op":"click","id":"form","selector":"input","nth":1})
        );
        change_operation(entry.as_object_mut().unwrap(), "url");
        assert_eq!(entry, json!({"op":"url","id":"form","value":""}));
    }
}
