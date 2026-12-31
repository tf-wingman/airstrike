//! Declarative desktop UI. Match item boundaries while ignoring braces in
//! comments and strings. Record labels as evidence, not one operation per label.

use super::{Source, role};
use crate::Inventory;
use regex::Regex;
use std::collections::BTreeMap;
use std::{path::Path, sync::LazyLock};

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?x)
    //[^\n]* | (?s:/\*.*?\*/)
    | (?P<public>export\s+)?(?:component|global)\s+(?P<component>[\w-]+)
      (?:\s*(?:inherits\s+|:)\s*(?P<base>[\w.-]+))?\s*\{
    | (?:(?P<id>[\w-]+)\s*:=\s*)?(?P<item>[A-Z][\w.]*)\s*\{
    | \bid\s*:\s*(?P<qid>[\w-]+)
    | \b(?:callback|signal)\s+(?P<callback>[\w-]+)
    | \b(?:text|title|label|placeholder-text|placeholderText|accessible-label|Accessible\.name)
        \s*:\s*(?:(?:@tr|qsTr|tr)\s*\(\s*)?(?:"(?P<label>(?:[^"\\\n]|\\.)+)"|'(?P<single>(?:[^'\\\n]|\\.)+)')
    | \b(?P<event>[\w-]+)\s*(?:\([^(){};]*\))?\s*=>
    | \b(?P<qml>on[A-Z][\w]*)\s*:
    | "(?:[^"\\]|\\.)*" | '(?:[^'\\]|\\.)*'
    | (?P<open>\{) | (?P<close>\})
"#,
    )
    .unwrap()
});
static HANDLER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\{?\s*(?:return\s+)?(?:([\w-]+)\.)?([\w-]+)\s*\(").unwrap());

#[derive(Default)]
struct Item {
    line: usize,
    owner: String,
    kind: String,
    id: String,
    component: bool,
    public: bool,
    labels: Vec<String>,
    events: Vec<(usize, String, String)>,
}

impl Item {
    fn finish(self, file: &mut Source<'_>) {
        let screen = role(&self.kind) == Some("screen") || role(&self.owner) == Some("screen");
        if self.component {
            file.symbol(self.line, "component", &self.owner);
            if screen || self.public {
                file.op(
                    self.line,
                    if screen { "screen" } else { "interface" },
                    &self.owner,
                    &self.owner,
                    self.labels.clone(),
                );
            }
        }
        let interactive = [
            "Button",
            "Action",
            "MenuItem",
            "TouchArea",
            "MouseArea",
            "CheckBox",
            "Switch",
            "Slider",
            "SpinBox",
            "ComboBox",
            "LineEdit",
            "TextInput",
            "TextField",
            "TextEdit",
        ]
        .iter()
        .any(|kind| self.kind.ends_with(kind));
        if self.events.is_empty() && (!interactive || self.component) {
            return;
        }
        let visible = self
            .labels
            .first()
            .cloned()
            .unwrap_or_else(|| self.id.clone());
        let control = if self.id.is_empty() {
            format!("{}[{visible}]", self.kind)
        } else {
            self.id.clone()
        };
        let symbol = format!("{}.{control}", self.owner);
        file.symbol(self.line, "control", &symbol);
        if self.events.is_empty() {
            if !visible.is_empty() {
                file.op(self.line, "action", &visible, &symbol, self.labels);
            } else {
                file.gap(self.line, "control label and binding are dynamic");
            }
            return;
        }
        for (line, event, target) in self.events {
            let binding = if self.id.is_empty() && !target.is_empty() {
                format!("{symbol}.{event}({target})")
            } else {
                format!("{symbol}.{event}")
            };
            let label = if visible.is_empty() {
                if target.is_empty() {
                    binding.clone()
                } else {
                    target.clone()
                }
            } else {
                visible.clone()
            };
            let mut aliases = self.labels.clone();
            aliases.extend([self.id.clone(), event, target.clone()]);
            file.op(line, "action", &label, &binding, aliases);
            file.call(&binding, &target);
        }
    }
}

pub(super) fn inspect(file: &mut Source<'_>, text: &str) {
    let stem = Path::new(file.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut stack: Vec<Option<Item>> = Vec::new();
    let (mut offset, mut line) = (0, 1);
    for c in TOKEN.captures_iter(text) {
        let whole = c.get(0).unwrap();
        line += text[offset..whole.start()]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        offset = whole.start();
        let get = |field| c.name(field).map(|v| v.as_str()).unwrap_or_default();
        if c.name("component").is_some() || c.name("item").is_some() {
            let component = stack.is_empty() || c.name("component").is_some();
            let owner = if let Some(name) = c.name("component") {
                name.as_str()
            } else if component {
                c.name("id").map_or(stem, |id| id.as_str())
            } else {
                stack
                    .iter()
                    .rev()
                    .flatten()
                    .next()
                    .map_or(stem, |n| &n.owner)
            };
            stack.push(Some(Item {
                owner: owner.to_owned(),
                line,
                component,
                public: c.name("public").is_some() || (component && file.path.ends_with(".qml")),
                kind: c
                    .name("item")
                    .map_or_else(|| get("base"), |s| s.as_str())
                    .to_owned(),
                id: get("id").to_owned(),
                ..Item::default()
            }));
        } else if c.name("open").is_some() {
            stack.push(None);
        } else if c.name("close").is_some() {
            if let Some(Some(item)) = stack.pop() {
                item.finish(file);
            }
        } else if let Some(Some(item)) = stack.last_mut() {
            if let Some(id) = c.name("qid") {
                item.id = id.as_str().to_owned();
            } else if let Some(label) = c.name("label").or_else(|| c.name("single")) {
                item.labels.push(label.as_str().to_owned());
                file.symbol(line, "label", label.as_str());
            } else if let Some(callback) = c.name("callback") {
                let name = callback.as_str();
                let symbol = format!("{}.{name}", item.owner);
                file.symbol(line, "callback", &symbol);
                file.op(line, "event", name, &symbol, vec![]);
            } else if let Some(event) = c.name("event").or_else(|| c.name("qml")) {
                let target = HANDLER
                    .captures(&text[whole.end()..])
                    .map(|h| {
                        let receiver = match h.get(1).map(|s| s.as_str()) {
                            None | Some("root" | "self") => &item.owner,
                            Some(other) => other,
                        };
                        format!("{receiver}.{}", &h[2])
                    })
                    .unwrap_or_default();
                item.events.push((line, event.as_str().to_owned(), target));
            }
        }
    }
    if !stack.is_empty() {
        file.gap(line, "unresolved UI block boundaries");
    }
}

/// Connect only observed Rust registrations and invocations. A name reused
/// by several components requires receiver information beyond static names.
pub(super) fn bindings(index: &mut Inventory) {
    let mut callbacks: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, op) in index.surfaces.iter().enumerate() {
        if op.kind == "event" && op.path.ends_with(".slint") {
            callbacks
                .entry(op.name.replace('-', "_"))
                .or_default()
                .push(i);
        }
    }
    for binding in index
        .symbols
        .iter()
        .filter(|s| s.kind == "callback_binding")
    {
        let Some((_, name)) = binding.name.split_once('_') else {
            continue;
        };
        let Some(owners) = callbacks.get(name) else {
            continue;
        };
        if let [owner] = owners.as_slice() {
            let op = &mut index.surfaces[*owner];
            if !op.aliases.contains(&binding.name) {
                op.aliases.push(binding.name.clone());
                op.aliases.sort();
            }
        } else {
            index.gaps.push(crate::Gap {
                path: binding.path.clone(),
                reason: format!(
                    "line {}: ambiguous UI callback {}",
                    binding.line, binding.name
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Options, scan};
    use std::fs;

    #[test]
    fn slint_labels_callbacks_and_controls_have_distinct_roles() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("editor.slint"),
            r#"
export component EditorWindow inherits Window {
    title: @tr("Document editor");
    callback save-requested(string);
    // Button { text: "ignored"; }
    VerticalBox {
        Text { text: "Document title"; }
        title-field := LineEdit { placeholder-text: "Name"; }
        save-button := Button {
            text: @tr("Save");
            accessible-label: "Save draft";
            clicked => { root.save-requested(title-field.text); }
        }
    }
}"#,
        )
        .unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let op = |name: &str| index.surfaces.iter().find(|s| s.name == name).unwrap();
        assert_eq!(op("EditorWindow").kind, "screen");
        assert_eq!(op("EditorWindow").aliases, ["Document editor"]);
        assert_eq!(op("Name").kind, "action");
        assert_eq!(op("Save").symbol, "EditorWindow.save-button.clicked");
        assert!(op("Save").aliases.contains(&"Save draft".to_owned()));
        assert_eq!(op("save-requested").callers, [op("Save").id.as_str()]);
        assert!(
            index
                .symbols
                .iter()
                .any(|s| s.name == "Document title" && s.kind == "label")
        );
        assert!(
            !index
                .surfaces
                .iter()
                .any(|s| s.name == "Document title" || s.name == "ignored")
        );
    }

    #[test]
    fn anonymous_buttons_do_not_inherit_each_others_callbacks() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("prompt.slint"),
            r#"
component ChoiceDialog inherits Window {
    callback commit();
    callback discard();
    Button { text: "Save"; clicked => { root.commit(); } }
    Button { text: "Don't save"; clicked => { root.discard(); } }
}"#,
        )
        .unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let op = |name: &str| index.surfaces.iter().find(|s| s.name == name).unwrap();
        assert_eq!(op("commit").callers, [op("Save").id.as_str()]);
        assert_eq!(op("discard").callers, [op("Don't save").id.as_str()]);
    }

    #[test]
    fn observed_rust_methods_bind_only_to_unambiguous_callbacks() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("edit.slint"),
            r#"
export component Editor inherits Window { callback save-requested(); callback close(); }
component Popup inherits Window { callback close(); }
"#,
        )
        .unwrap();
        fs::write(
            root.path().join("wire.rs"),
            r#"
fn bind() {
    ui.on_save_requested(move || persist());
    ui.invoke_save_requested();
    other.on_close(move || close());
}
"#,
        )
        .unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let op = index
            .surfaces
            .iter()
            .find(|s| s.name == "save-requested")
            .unwrap();
        assert_eq!(op.aliases, ["invoke_save_requested", "on_save_requested"]);
        assert_eq!(op.callers, ["wire.rs#bind"]);
        assert!(
            index
                .surfaces
                .iter()
                .filter(|s| s.name == "close")
                .all(|s| s.callers.is_empty())
        );
        assert!(
            index
                .gaps
                .iter()
                .any(|g| g.reason.contains("ambiguous UI callback"))
        );
    }

    #[test]
    fn qml_controls_link_to_declared_signals() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("Inbox.qml"),
            r#"
ApplicationWindow {
    signal refreshRequested()
    Button { id: reload; text: qsTr("Refresh"); onClicked: root.refreshRequested() }
}"#,
        )
        .unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        assert!(
            index
                .surfaces
                .iter()
                .any(|s| s.name == "Inbox" && s.kind == "screen")
        );
        assert!(
            index
                .surfaces
                .iter()
                .any(|s| s.symbol == "Inbox.reload.onClicked" && s.name == "Refresh")
        );
        assert!(
            index
                .surfaces
                .iter()
                .any(|s| s.name == "refreshRequested" && s.callers.len() == 1)
        );
    }
}
