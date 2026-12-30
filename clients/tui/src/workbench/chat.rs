//! The transcript follows a Target, independent of the active page and its
//! navigation history. A refresh must never move the workspace cursor.
use super::*;
use crate::{editor::Form, sheet::Position, wire::Change};
use airstrike_model::{ChatView, Message};
use std::collections::HashMap;

pub struct ChatPanel {
    pub visible: bool,
    pub focused: bool,
    pub agent: String,
    pub sheet: Sheet,
    pub position: Position,
    pub drafts: HashMap<String, (Box<ChatView>, Form)>,
    transcript: Option<Position>,
}

impl Default for ChatPanel {
    fn default() -> Self {
        Self {
            visible: false,
            focused: false,
            agent: String::new(),
            sheet: Sheet::new("Chat", "", ""),
            position: Position::default(),
            drafts: HashMap::new(),
            transcript: None,
        }
    }
}

impl ChatPanel {
    pub fn choosing(&self) -> bool {
        self.transcript.is_some()
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.focused = false;
        self.restore();
    }

    fn restore(&mut self) {
        if let Some(previous) = self.transcript.take() {
            self.position = previous;
        }
    }
}

impl Workbench {
    pub fn active_view(&self) -> (&Sheet, &Position) {
        if self.chat.focused {
            (&self.chat.sheet, &self.chat.position)
        } else {
            (&self.sheet, &self.route.position)
        }
    }

    pub fn move_focus(&mut self, key: KeyCode) -> bool {
        if self.chat.focused {
            self.chat.position.navigate(&self.chat.sheet, key)
        } else {
            self.route.position.navigate(&self.sheet, key)
        }
    }

    pub fn show_chat(&mut self, agent: Option<String>) {
        let Some(detail) = self.store.detail.as_deref() else {
            return;
        };
        let panel = &mut self.chat;
        let ctx = Context {
            session: &self.session,
            store: &self.store,
            detail,
        };
        panel.restore();
        let key = agent.unwrap_or_else(|| {
            if panel.agent.is_empty() {
                ctx.coordinator().map(|a| a.key.clone()).unwrap_or_default()
            } else {
                panel.agent.clone()
            }
        });
        if panel.agent != key {
            panel.agent = key;
            panel.position = Position::default();
            if let Some(last) = self
                .store
                .messages
                .get(&panel.agent)
                .and_then(|items| items.last())
            {
                panel.position.cursor.select(last.id.to_string());
            }
        }
        panel.visible = true;
        panel.focused = true;
        self.fetch_chat();
        self.rebuild_chat();
    }

    pub fn choose_agent(&mut self) {
        if self.chat.choosing() {
            self.chat.restore();
        } else {
            self.chat.transcript = Some(std::mem::take(&mut self.chat.position));
        }
        self.rebuild_chat();
    }

    pub(super) fn fetch_chat(&mut self) {
        if self.chat.visible && !self.chat.agent.is_empty() {
            self.queue.read(Fetch::Messages(self.chat.agent.clone()));
        }
    }

    pub fn rebuild_chat(&mut self) {
        let Some(detail) = self.store.detail.as_deref() else {
            return;
        };
        if !self.chat.visible {
            return;
        }
        let ctx = Context {
            session: &self.session,
            store: &self.store,
            detail,
        };
        self.chat.sheet = if self.chat.choosing() {
            let mut choices = ctx.chat_agents();
            for row in &mut choices.rows {
                if self.chat.drafts.contains_key(&row.id) {
                    row.title.push_str(" · Draft");
                }
            }
            choices
        } else {
            let mut page = ctx.chat(&self.chat.agent);
            if self.chat.drafts.contains_key(&self.chat.agent) {
                page.title.push_str(" · Draft");
                if let Some(button) = page.actions.iter_mut().find(|button| button.key == 'a') {
                    button.label = "Resume draft".into();
                }
            }
            page
        };
        self.chat.sheet.filter(&self.chat.position.filter);
    }

    pub(super) fn messages(&mut self, agent: String, messages: Vec<Message>) {
        if messages
            .iter()
            .any(|m| m.agent != agent || Some(m.target_id) != self.queue.target())
        {
            self.notify(
                Tone::Warn,
                "This thread did not match the selected Target and Agent.",
            );
            return;
        }
        let position = self
            .chat
            .transcript
            .as_mut()
            .unwrap_or(&mut self.chat.position);
        if self.chat.agent == agent && position.filter.is_empty() && !position.fullscreen {
            let at_end = self
                .store
                .messages
                .get(&agent)
                .and_then(|old| old.last())
                .is_none_or(|last| position.cursor.anchored_on(&last.id.to_string()));
            if at_end && let Some(last) = messages.last() {
                position.cursor.select(last.id.to_string());
            }
        }
        self.store.messages.insert(agent, messages);
        self.rebuild_chat();
    }

    pub(super) fn sent(&mut self, request: &Operation, message: Message) {
        let agent = message.agent.clone();
        if Some(message.target_id) != self.queue.target()
            || !matches!(request, Operation::Write(w) if matches!(&w.change, Change::Message(body) if body.agent == agent))
        {
            self.notify(
                Tone::Warn,
                "The chat receipt did not match this Target and Agent. Refreshing.",
            );
            return;
        }
        if agent == self.chat.agent && !self.chat.choosing() {
            self.chat.position.search(String::new());
            self.chat.position.cursor.select(message.id.to_string());
        }
        self.store.messages.entry(agent).or_default().push(message);
    }
}
