//! Keyboard forms over the server's JSON records. Only changed fields are
//! written back so a simple edit preserves unknown, hidden and multiline data.

use crate::theme::Ink;
use airstrike_sdk::display_text;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use ratatui_textarea::{CursorMove, TextArea, WrapMode};
use serde_json::Value;

#[derive(Clone)]
pub enum Kind {
    Text,
    Secret,
    Multiline,
    Number,
    List,
    Toggle,
    Choice(Vec<String>),
    Json,
}

impl Kind {
    pub fn choices<T: ToString>(items: &[T]) -> Self {
        Self::Choice(items.iter().map(ToString::to_string).collect())
    }

    fn multiline(&self) -> bool {
        matches!(self, Self::Multiline | Self::Json)
    }

    fn hint(&self) -> &'static str {
        match self {
            Self::Choice(_) | Self::Toggle => "← → or Space to change",
            Self::List => "Comma-separated values",
            Self::Number => "Whole number",
            Self::Json => "JSON · Enter for newline",
            Self::Multiline => "Enter for newline",
            Self::Secret => "Masked input",
            Self::Text => "Ctrl+A selects all",
        }
    }

    fn initial(&self, value: &Value) -> String {
        match self {
            Self::Json => serde_json::to_string_pretty(value).unwrap_or_default(),
            Self::List => value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            _ if value.is_null() => String::new(),
            _ => value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string()),
        }
    }

    fn parse(&self, text: String) -> Result<Value, String> {
        let trimmed = text.trim();
        match self {
            Self::Number => trimmed
                .parse::<u32>()
                .map(Value::from)
                .map_err(|_| "Expected a nonnegative whole number".into()),
            Self::Json => airstrike_model::strict_json(trimmed).map_err(|err| err.to_string()),
            Self::List => Ok(Value::Array(
                trimmed
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(Value::from)
                    .collect(),
            )),
            Self::Toggle => Ok(Value::Bool(trimmed == "true")),
            Self::Choice(choices) if choices.iter().any(|c| c == trimmed) => {
                if trimmed.is_empty() {
                    Ok(Value::Null)
                } else {
                    Ok(Value::from(trimmed))
                }
            }
            Self::Choice(_) => Err("Select a value with ← →".into()),
            _ => Ok(Value::String(text)),
        }
    }
}

pub struct Entry {
    path: String,
    label: String,
    kind: Kind,
    help: String,
    required: bool,
    input: TextArea<'static>,
    changed: bool,
}

impl Entry {
    /// A dotted path updates a nested object, an empty path replaces the root.
    pub fn new(path: impl Into<String>, label: impl AsRef<str>, kind: Kind) -> Self {
        Self {
            path: path.into(),
            label: display_text(label.as_ref()).replace(['\n', '\t'], " "),
            kind,
            help: String::new(),
            required: false,
            input: TextArea::default(),
            changed: false,
        }
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = display_text(&help.into());
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    fn value(&self) -> String {
        self.input.lines().join("\n")
    }

    fn put(&mut self, raw: &str) {
        let mut text = display_text(raw);
        if !self.kind.multiline() {
            text = text.replace(['\n', '\t'], " ");
        }
        self.input = text.split('\n').collect();
        match self.kind {
            Kind::Secret => self.input.set_mask_char('•'),
            Kind::Multiline => self.input.set_wrap_mode(WrapMode::WordOrGlyph),
            Kind::Json => self.input.set_tab_length(2),
            _ => {}
        }
        if !self.kind.multiline() {
            self.input.move_cursor(CursorMove::End);
        }
    }

    fn paste(&mut self, data: &str) {
        if matches!(self.kind, Kind::Choice(_) | Kind::Toggle) {
            return;
        }
        let text = display_text(&data.replace("\r\n", "\n").replace('\r', "\n"));
        let text = if self.kind.multiline() {
            text
        } else {
            text.trim_end_matches('\n').replace(['\n', '\t'], " ")
        };
        self.changed |= self.input.insert_str(text);
    }

    fn key(&mut self, key: KeyEvent) {
        if matches!(self.kind, Kind::Choice(_) | Kind::Toggle) {
            let by = match key.code {
                KeyCode::Left | KeyCode::Char('-') => -1,
                KeyCode::Right | KeyCode::Char(' ' | '+') => 1,
                _ => return,
            };
            let value = self.value();
            if let Kind::Choice(choices) = &self.kind {
                if choices.is_empty() {
                    return;
                }
                let i = choices
                    .iter()
                    .position(|c| *c == value)
                    .map(|i| (i as isize + by).rem_euclid(choices.len() as isize) as usize)
                    .unwrap_or_default();
                let next = choices[i].clone();
                self.put(&next);
            } else {
                self.put(if value == "true" { "false" } else { "true" });
            }
            self.changed = true;
        } else if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('a') {
            self.input.select_all();
        } else if !matches!(key.code, KeyCode::Char(c) if c.is_control()) {
            self.changed |= self.input.input(key);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Continue,
    Cancel,
    Submit,
}

pub struct Form {
    pub title: String,
    fields: Vec<Entry>,
    original: Value,
    current: usize,
    warning: String,
    discard: bool,
    submit: &'static str,
}

impl Form {
    pub fn new(title: impl Into<String>, original: Value, mut fields: Vec<Entry>) -> Self {
        assert!(!fields.is_empty());
        for field in &mut fields {
            let value = field
                .path
                .split('.')
                .filter(|p| !p.is_empty())
                .fold(&original, |node, name| &node[name]);
            field.put(&field.kind.initial(value));
        }
        Self {
            title: display_text(&title.into()),
            fields,
            original,
            current: 0,
            warning: String::new(),
            discard: false,
            submit: "Save",
        }
    }

    pub fn submit_label(mut self, label: &'static str) -> Self {
        self.submit = label;
        self
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.warning = display_text(&message.into());
    }

    /// Keep the editing cursor, but never resume halfway through a discard.
    pub fn pause(mut self) -> Option<Self> {
        self.discard = false;
        self.warning.clear();
        self.fields
            .iter()
            .any(|f| !f.input.is_empty())
            .then_some(self)
    }

    pub fn paste(&mut self, text: &str) {
        self.discard = false;
        self.warning.clear();
        self.fields[self.current].paste(text);
    }

    pub fn key(&mut self, key: KeyEvent) -> Edit {
        self.warning.clear();
        let dirty = self.fields.iter().any(|entry| entry.changed);
        if key.code == KeyCode::Esc {
            if !dirty
                || self.discard
                || self
                    .fields
                    .iter()
                    .any(|field| matches!(field.kind, Kind::Secret))
            {
                return Edit::Cancel;
            }
            self.discard = true;
            self.error("Press Esc again to discard this draft.");
            return Edit::Continue;
        }
        self.discard = false;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::F(2) => return Edit::Submit,
            KeyCode::Char('s') if ctrl => return Edit::Submit,
            KeyCode::Tab => self.next(),
            KeyCode::BackTab => self.prev(),
            KeyCode::Enter if !self.fields[self.current].kind.multiline() => {
                if self.fields.len() == 1 {
                    return Edit::Submit;
                }
                self.next();
            }
            KeyCode::Up if !self.fields[self.current].kind.multiline() => self.prev(),
            KeyCode::Down if !self.fields[self.current].kind.multiline() => self.next(),
            _ => self.fields[self.current].key(key),
        }
        Edit::Continue
    }

    fn next(&mut self) {
        self.current = (self.current + 1) % self.fields.len();
    }

    fn prev(&mut self) {
        self.current = (self.current + self.fields.len() - 1) % self.fields.len();
    }

    pub fn values(&mut self) -> Option<Value> {
        let mut result = self.original.clone();
        for (i, field) in self.fields.iter().enumerate() {
            let text = field.value();
            if field.required && text.trim().is_empty() {
                self.current = i;
                self.warning = format!("{} is required.", field.label);
                return None;
            }
            if !field.changed {
                continue;
            }
            match field.kind.parse(text) {
                Ok(value) => {
                    let node = field
                        .path
                        .split('.')
                        .filter(|p| !p.is_empty())
                        .fold(&mut result, |node, name| &mut node[name]);
                    *node = value;
                }
                Err(msg) => {
                    self.current = i;
                    self.warning = format!("{} · {msg}", field.label);
                    return None;
                }
            }
        }
        Some(result)
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, ink: Ink) {
        if area.width < 10 || area.height < 6 {
            return;
        }
        // Keep a short prompt and its instructions together on wide terminals.
        let area = if self.fields.iter().any(|field| field.kind.multiline()) {
            area
        } else {
            let width = area.width.min(92);
            let height = area.height.min(self.fields.len() as u16 + 6);
            Rect::new(
                area.x + (area.width - width) / 2,
                area.y + (area.height - height) / 2,
                width,
                height,
            )
        };
        let block = Block::new()
            .borders(Borders::ALL)
            .style(ink.panel)
            .border_style(ink.border)
            .title(Line::from(vec![
                Span::styled(format!(" {} ", self.title), ink.title),
                Span::styled(
                    format!(" {}/{} ", self.current + 1, self.fields.len()),
                    ink.muted,
                ),
            ]));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [body, note, keys] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(inner);
        let field = &self.fields[self.current];
        let hint = if self.warning.is_empty() {
            let hint = if field.help.is_empty() {
                field.kind.hint().to_owned()
            } else {
                format!("{} · {}", field.kind.hint(), field.help)
            };
            Paragraph::new(hint).style(ink.muted)
        } else {
            Paragraph::new(display_text(&self.warning)).style(ink.warn)
        };
        frame.render_widget(hint.wrap(Wrap { trim: false }), note);
        let nav = if self.fields.len() > 1 {
            "   Tab / Shift+Tab fields"
        } else {
            ""
        };
        frame.render_widget(
            Line::styled(
                format!(" F2 / Ctrl+S {}   Esc cancel{nav}", self.submit),
                ink.title,
            ),
            keys,
        );

        let multiline = field.kind.multiline();
        let count = self.fields.len();
        let height = usize::from(body.height);
        let expansion = if multiline {
            height.saturating_sub((count - 1).min(height / 3) + 1)
        } else {
            0
        };
        let rows = height.saturating_sub(expansion).min(count);
        let offset = self.current.saturating_sub(rows / 2).min(count - rows);
        let mut y = body.y;
        for (i, field) in self.fields.iter_mut().enumerate().skip(offset).take(rows) {
            let selected = i == self.current;
            let label = format!(
                "{} {}{}",
                if selected { "›" } else { " " },
                field.label,
                if field.required { " *" } else { "" }
            );
            let width = 22.min(body.width / 2);
            let left = Rect::new(body.x, y, width, 1);
            let right = Rect::new(body.x + width, y, body.width - width, 1);
            frame.render_widget(
                Line::styled(label, if selected { ink.title } else { ink.muted }),
                left,
            );
            if selected {
                let area = if expansion > 0 {
                    Rect::new(body.x, y + 1, body.width, expansion as u16)
                } else {
                    right
                };
                field.input.set_style(ink.base);
                field
                    .input
                    .set_cursor_style(Style::default().add_modifier(Modifier::REVERSED));
                field.input.set_cursor_line_style(Style::default());
                field.input.set_selection_style(ink.badge);
                if matches!(field.kind, Kind::Json) {
                    field.input.set_line_number_style(ink.muted);
                }
                if matches!(field.kind, Kind::Choice(_)) {
                    field.input.set_placeholder_style(ink.muted);
                    field.input.set_placeholder_text("Automatic");
                }
                frame.render_widget(&field.input, area);
                y += expansion as u16;
            } else {
                let preview = if matches!(field.kind, Kind::Secret) {
                    "••••".to_owned()
                } else if field.input.is_empty() {
                    "—".to_owned()
                } else if field.kind.multiline() && field.input.lines().len() > 1 {
                    format!("{} lines", field.input.lines().len())
                } else {
                    field.value()
                };
                frame.render_widget(Line::raw(preview), right);
            }
            y += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Depth;
    use airstrike_sdk::Theme;
    use ratatui::{Terminal, backend::TestBackend};
    use serde_json::json;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn replace(form: &mut Form, data: &str) {
        form.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        form.paste(data);
    }

    #[test]
    fn edit_nested_record_preserves_unedited_fields() {
        let mut form = Form::new(
            "Update",
            json!({
                "check": {"value": "old", "rule": "custom"},
                "tags": [], "keep": "\u{1b}literal", "disabled": false, "secret": 3,
            }),
            vec![
                Entry::new("check.value", "Check", Kind::Text).required(),
                Entry::new("tags", "Tags", Kind::List),
                Entry::new("disabled", "Disabled", Kind::Toggle),
                Entry::new("keep", "Text", Kind::Multiline),
            ],
        );
        replace(&mut form, "São Paulo");
        form.key(key(KeyCode::Tab));
        form.paste("local, remote, ,");
        form.key(key(KeyCode::Enter));
        form.key(key(KeyCode::Right));
        assert_eq!(form.key(key(KeyCode::F(2))), Edit::Submit);
        let document = form.values().unwrap();
        assert_eq!(
            document["check"],
            json!({"value":"São Paulo","rule":"custom"})
        );
        assert_eq!(document["tags"], json!(["local", "remote"]));
        assert_eq!(document["keep"], "\u{1b}literal");
        assert_eq!(document["disabled"], true);
        assert_eq!(document["secret"], 3);
    }

    #[test]
    fn validation_focuses_bad_input_and_escape_protects_a_draft() {
        let mut form = Form::new(
            "Edit",
            json!({"timeout":12,"code":[]}),
            vec![
                Entry::new("timeout", "Timeout", Kind::Number),
                Entry::new("code", "Plan", Kind::Json),
            ],
        );
        replace(&mut form, "-1");
        form.key(key(KeyCode::Down));
        replace(&mut form, "broken");
        assert!(form.values().is_none());
        assert_eq!(form.current, 0);
        replace(&mut form, "25");
        assert!(form.values().is_none());
        assert_eq!(form.current, 1);
        replace(&mut form, "[\r\n true\r\n]");
        assert_eq!(form.values(), Some(json!({"timeout":25,"code":[true]})));
        assert_eq!(form.key(key(KeyCode::Esc)), Edit::Continue);
        assert_eq!(form.key(key(KeyCode::Esc)), Edit::Cancel);
    }

    #[test]
    fn duplicate_json_keys_cannot_silently_replace_nested_settings() {
        let mut form = Form::new(
            "Target definition",
            json!({}),
            vec![Entry::new("", "Definition", Kind::Json)],
        );
        replace(&mut form, r#"{"hosts":[{"test":false,"\u0074est":true}]}"#);
        assert!(form.values().is_none());
        assert!(form.warning.contains("repeated object key"));
        replace(&mut form, r#"{"hosts":[{"test":false}]}"#);
        assert_eq!(form.values().unwrap()["hosts"][0]["test"], false);
    }

    #[test]
    fn compact_login_never_draws_the_token() {
        let mut form = Form::new(
            "Sign in",
            json!(""),
            vec![Entry::new("", "Token", Kind::Secret)],
        );
        form.paste("private-token\n");
        assert_eq!(form.values(), Some(json!("private-token")));
        for size in [(24, 8), (120, 30)] {
            let mut terminal = Terminal::new(TestBackend::new(size.0, size.1)).unwrap();
            let ink = Ink::new(Theme::MonokaiDark, Depth::Mono);
            terminal.draw(|f| form.render(f, f.area(), ink)).unwrap();
            let screen = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            assert!(screen.contains("•••"));
            assert!(!screen.contains("private"));
        }
    }
}
