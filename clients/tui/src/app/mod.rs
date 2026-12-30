//! Input controller. Every operation is derived from the selected row or
//! active page. Remote writes change the workspace only after acknowledgment.

mod chat;
mod commands;
mod design;
mod matrices;
mod render;
mod review;

use crate::{
    draft::{Draft, StepDraft},
    editor::{Edit, Entry, Form, Kind},
    navigation::Workspace,
    sheet::{self, Position, Tone},
    state::{Command, Page},
    theme::{self, Depth},
    views::Sheet,
    wire::{Change, Completion, Fetch},
    workbench::{Update, Workbench},
};
use airstrike_model::{Incident, IncidentCommand};
use airstrike_sdk::{Client, ReportFormat, Theme, save_export, validate_url};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

enum Purpose {
    Login,
    Search,
    NewTarget,
    UpdateTarget,
    Draft(Box<Draft>),
    BulkTick(i32),
    SetIntent(i32),
    Design(i32, crate::state::MatrixDraft),
    RetireMatrix(i32, String),
    Case(Arc<Draft>),
    ChooseTask(Arc<StepDraft>),
    Step(Arc<StepDraft>),
    Member,
    Scope,
    FindRun,
    Chat(String, Box<airstrike_model::ChatView>),
    Incident(Box<Incident>, IncidentCommand),
    Review(Box<crate::review::Subject>),
    ExportReport(Uuid, ReportFormat),
    ExportArtifact(Uuid, Uuid),
}

struct Dialog {
    form: Form,
    purpose: Purpose,
    previous: Option<Box<Dialog>>,
}

enum Approval {
    Submit(Box<Change>),
    Reconcile,
    Quit,
}

enum Overlay {
    Commands(Position),
    Reader {
        title: String,
        text: String,
        offset: u16,
    },
    Confirm {
        title: String,
        text: String,
        offset: u16,
        approval: Approval,
    },
}

pub struct App {
    pub work: Workbench,
    pub client: Option<Client>,
    pub theme: Theme,
    depth: Depth,
    server: String,
    origin: String,
    dialog: Option<Dialog>,
    overlay: Option<Overlay>,
    pub quit: bool,
}

impl App {
    pub fn new(
        server: String,
        client: Option<Client>,
        requested: Option<Uuid>,
        theme: Theme,
        depth: Depth,
    ) -> Result<Self, airstrike_sdk::Error> {
        let origin = validate_url(&server)?.origin().ascii_serialization();
        let mut app = Self {
            work: Workbench::new(requested),
            client,
            theme,
            depth,
            server,
            origin,
            dialog: None,
            overlay: None,
            quit: false,
        };
        if app.client.is_some() {
            app.work.refresh();
        } else {
            app.login();
        }
        Ok(app)
    }

    fn login(&mut self) {
        self.dialog = Some(Dialog {
            form: Form::new(
                "Sign in to AirStrike",
                json!(""),
                vec![
                    Entry::new("", "Access token", Kind::Secret)
                        .required()
                        .help("Session only. Press Enter to sign in."),
                ],
            )
            .submit_label("Sign in"),
            purpose: Purpose::Login,
            previous: None,
        });
    }

    pub fn receive(&mut self, done: Completion) {
        match self.work.receive(done) {
            Update::Ignored | Update::Data => {}
            Update::Accepted | Update::Uncertain => {
                self.dialog = None;
                self.overlay = None;
            }
            Update::Rejected(message) => {
                if let Some(dialog) = &mut self.dialog {
                    dialog.form.error(message);
                }
            }
            Update::SignedOut => {
                self.client = None;
                self.overlay = None;
                self.login();
            }
            Update::ContextLost => {
                self.dialog = None;
                self.overlay = None;
            }
            Update::Artifact(path, bytes) => match save_export(&path, &bytes) {
                Ok(()) => self.work.notify(
                    Tone::Good,
                    format!("Saved {} bytes to {}.", bytes.len(), path.display()),
                ),
                Err(error) => self
                    .work
                    .notify(Tone::Fail, format!("Export failed · {error}")),
            },
        }
    }

    pub fn tick(&mut self, heartbeat: bool) {
        if self.client.is_some() {
            self.work.tick(heartbeat);
        }
    }

    fn ask(&mut self, title: impl Into<String>, text: impl Into<String>, approval: Approval) {
        self.overlay = Some(Overlay::Confirm {
            title: title.into(),
            text: text.into(),
            offset: 0,
            approval,
        });
    }

    fn confirm(&mut self, title: impl Into<String>, text: impl Into<String>, change: Change) {
        self.ask(title, text, Approval::Submit(Box::new(change)));
    }

    fn help(&mut self) {
        self.overlay = Some(Overlay::Reader {
            title: "Keyboard reference".into(),
            text: include_str!("help.txt").into(),
            offset: 0,
        });
    }

    fn cycle_theme(&mut self) {
        self.theme = theme::next(self.theme);
        match theme::remember(self.theme) {
            Ok(()) => self
                .work
                .notify(Tone::Accent, format!("Theme · {}", self.theme)),
            Err(error) => self.work.notify(
                Tone::Warn,
                format!("{} · unable to save preference · {error}", self.theme),
            ),
        }
    }

    fn request_quit(&mut self) {
        if self.work.queue.busy() || self.work.queue.uncertain.is_some() {
            self.ask("Leave with a pending request?", "AirStrike may already have accepted the change. Exiting loses this client's request key. Accepted runs continue on the server.", Approval::Quit);
        } else if self.dialog.is_some() || !self.work.chat.drafts.is_empty() {
            self.ask(
                "Discard drafts and quit?",
                "All unsent drafts will be lost.",
                Approval::Quit,
            );
        } else {
            self.quit = true;
        }
    }

    pub fn paste(&mut self, text: &str) {
        if self.overlay.is_none()
            && !self.work.queue.busy()
            && let Some(dialog) = &mut self.dialog
        {
            dialog.form.paste(text);
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => {
                    self.request_quit();
                    return;
                }
                KeyCode::Char('t') => {
                    self.cycle_theme();
                    return;
                }
                _ => {}
            }
        }
        if self.overlay.is_some() {
            self.overlay_key(key);
            return;
        }
        if self.dialog.is_some() {
            self.edit_key(key);
            return;
        }
        if key
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
        {
            return;
        }
        if let Err(error) = self.main_key(key) {
            self.work.notify(Tone::Warn, error);
        }
    }

    fn edit_key(&mut self, key: KeyEvent) {
        if self.work.queue.busy() {
            return;
        }
        if key.code == KeyCode::F(4)
            && let Some(view) = self.chat_context()
        {
            self.overlay = Some(Overlay::Reader {
                title: "Attached selection".into(),
                text: format!(
                    "Target  {}\nPage  {}\n\n{}",
                    view.target_id,
                    chat::page_label(&view.page),
                    chat::context_label(view)
                ),
                offset: 0,
            });
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if key.code == KeyCode::F(6)
            && let Purpose::Chat(agent, view) = dialog.purpose
        {
            self.work.chat.focused = false;
            if let Some(form) = dialog.form.pause() {
                self.work.chat.drafts.insert(agent, (view, form));
                self.work.rebuild_chat();
                self.work
                    .notify(Tone::Muted, "Draft paused. Press F6 then a to resume.");
            }
            return;
        }
        match dialog.form.key(key) {
            Edit::Cancel => {
                if matches!(dialog.purpose, Purpose::Login) {
                    self.quit = true;
                }
                if matches!(dialog.purpose, Purpose::Search) {
                    self.work.rebuild();
                }
                self.dialog = dialog.previous.map(|prior| *prior);
                return;
            }
            Edit::Continue => {}
            Edit::Submit => {
                if let Some(values) = dialog.form.values() {
                    match self.submit(&dialog.purpose, values) {
                        Ok(()) if !self.work.queue.busy() && self.overlay.is_none() => {
                            if let Some(next) = &mut self.dialog {
                                next.previous = Some(Box::new(dialog));
                            }
                            return;
                        }
                        Ok(()) => {}
                        Err(error) => dialog.form.error(error.to_string()),
                    }
                }
            }
        }
        self.dialog = Some(dialog);
    }

    fn main_key(&mut self, key: KeyEvent) -> Result<(), &'static str> {
        if self.work.store.detail.is_some() {
            match key.code {
                KeyCode::Char('c' | '7') => {
                    if self.work.chat.visible {
                        self.work.chat.close();
                    } else {
                        self.work.show_chat(None);
                    }
                    return Ok(());
                }
                KeyCode::F(6) => {
                    if self.work.chat.focused {
                        self.work.chat.focused = false;
                    } else {
                        self.work.show_chat(None);
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        if self.work.store.detail.is_some()
            && let Some(workspace) = Workspace::shortcut(self.work.route.page.workspace(), key)
        {
            self.work.open(Page::root(workspace));
            return Ok(());
        }
        match key.code {
            KeyCode::Left | KeyCode::Right
                if !self.work.chat.focused
                    && !self.work.route.position.fullscreen
                    && self.work.sheet.table.is_some() =>
            {
                let step = if key.code == KeyCode::Left { -1 } else { 1 };
                self.work.route.position.column = self
                    .work
                    .sheet
                    .table
                    .as_ref()
                    .and_then(|table| table.column(step))
                    .map(str::to_owned);
                self.work.route.position.detail_scroll = 0;
                self.work.rebuild();
            }
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('T') => self.cycle_theme(),
            KeyCode::Char('t') => self.work.switch(None)?,
            KeyCode::Char('?') => self.help(),
            KeyCode::Char('!') => {
                self.overlay = Some(Overlay::Reader {
                    title: "Last notification".into(),
                    text: if self.work.notice.1.is_empty() {
                        "No notifications for this workspace yet.".into()
                    } else {
                        self.work.notice.1.clone()
                    },
                    offset: 0,
                })
            }
            KeyCode::Char('r') => self.work.refresh(),
            KeyCode::Char('R') => {
                let pending = self
                    .work
                    .queue
                    .uncertain
                    .as_ref()
                    .ok_or("No uncertain request")?;
                if self.work.queue.stale {
                    self.work.refresh();
                    return Err("Waiting for a fresh snapshot. Press R after reconnecting.");
                }
                self.ask("Reconcile request",format!("Request {}\n\nResend the original body with the same key to recover the server response. The server may apply it now if the first delivery failed.",pending.id), Approval::Reconcile);
            }
            KeyCode::Char(' ' | ':') => self.overlay = Some(Overlay::Commands(Position::default())),
            KeyCode::Char('/') => {
                if !self.work.chat.focused
                    && let Some(logs) = &mut self.work.store.logs
                    && matches!(self.work.route.page, Page::Logs(_))
                {
                    logs.follow = false;
                    self.work.rebuild();
                }
                self.dialog = Some(Dialog {
                    purpose: Purpose::Search,
                    previous: None,
                    form: Form::new(
                        "Filter this view",
                        json!(self.work.active_view().1.filter),
                        vec![
                            Entry::new("", "Find", Kind::Text)
                                .help("Match every word. Enter applies, Esc on the list clears."),
                        ],
                    )
                    .submit_label("Apply"),
                });
            }
            _ => {
                if !self.work.chat.focused
                    && matches!(self.work.route.page, Page::Logs(_))
                    && let Some(feed) = &mut self.work.store.logs
                    && feed.follow
                    && matches!(
                        key.code,
                        KeyCode::Up | KeyCode::PageUp | KeyCode::Home | KeyCode::Char('k' | 'i')
                    )
                {
                    feed.follow = false;
                    self.work.rebuild();
                }
                if self.work.move_focus(key.code) {
                    if key.code == KeyCode::Esc {
                        self.work.rebuild();
                    }
                    return Ok(());
                }
                match key.code {
                    KeyCode::Esc if self.work.chat.focused && self.work.chat.choosing() => {
                        self.work.choose_agent();
                    }
                    KeyCode::Esc if self.work.chat.focused => self.work.chat.close(),
                    KeyCode::Esc => self.work.back()?,
                    KeyCode::Enter => self.dispatch('\n'),
                    KeyCode::Char(c) => self.dispatch(c),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn dispatch(&mut self, key: char) {
        let (sheet, position) = self.work.active_view();
        let button = sheet.commands(&position.cursor).find(|b| b.key == key);
        let command = match button {
            Some(button) if button.disabled.is_some() => {
                self.work
                    .notify(Tone::Warn, button.disabled.unwrap_or_default());
                return;
            }
            Some(button) => button.action.clone(),
            None if key == '\n' => Command::Inspect,
            None => {
                self.work.notify(
                    Tone::Muted,
                    "Press Space for available actions or ? for help.",
                );
                return;
            }
        };
        if let Err(error) = self.act(command) {
            self.work.notify(Tone::Warn, error.to_string());
        }
    }

    fn actions(&self) -> Sheet {
        let mut menu = Sheet::new(
            "Actions",
            "Enter selects · Esc closes",
            "No commands on this view.",
        );
        let (sheet, position) = self.work.active_view();
        for button in sheet.commands(&position.cursor) {
            let mut row = sheet::Row::new(
                button.key,
                button.hint(),
                button.disabled.unwrap_or_default(),
            );
            if button.disabled.is_some() {
                row = row.badge(Tone::Muted, "Disabled");
            } else {
                row = row.detail("Press Enter or the shortcut to select this action.");
            }
            menu.push(row);
        }
        menu
    }

    fn submit_confirmed(&mut self, change: Change) -> Result<(), &'static str> {
        match &change {
            Change::Message(body) => {
                self.check_chat(body)?;
            }
            Change::Reference(subject, ..) => {
                self.current_review(subject)?;
            }
            Change::Start(start)
                if self.work.store.launchable().is_none_or(|plan| {
                    plan.digest != start.digest || plan.scope != start.scope
                }) =>
            {
                return Err("Preview changed. Review the current plan again.");
            }
            _ => {}
        }
        self.work.queue.write(change)
    }

    fn overlay_key(&mut self, key: KeyEvent) {
        let Some(mut overlay) = self.overlay.take() else {
            return;
        };
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            return;
        }
        if key.code == KeyCode::Char('y')
            && let Overlay::Confirm { approval, .. } = overlay
        {
            let result = match approval {
                Approval::Submit(change) => self.submit_confirmed(*change),
                Approval::Reconcile => self.work.queue.reconcile(),
                Approval::Quit => {
                    self.quit = true;
                    Ok(())
                }
            };
            if let Err(reason) = result {
                if let Some(dialog) = &mut self.dialog {
                    dialog.form.error(reason);
                }
                self.work.notify(Tone::Warn, reason);
            }
            return;
        }
        match &mut overlay {
            Overlay::Confirm { offset, .. } => {
                if key.code == KeyCode::Char('n') {
                    return;
                }
                sheet::scroll(
                    offset,
                    key.code,
                    self.work.route.position.page_size.max(1) as u16,
                );
            }
            Overlay::Reader { offset, .. } => {
                if key.code == KeyCode::Char('?') {
                    return;
                }
                sheet::scroll(
                    offset,
                    key.code,
                    self.work.route.position.page_size.max(1) as u16,
                );
            }
            Overlay::Commands(position) => {
                let menu = self.actions();
                if key.code == KeyCode::Char(' ') {
                    return;
                }
                let shortcut = match key.code {
                    KeyCode::Enter => menu
                        .selected(&position.cursor)
                        .and_then(|row| row.id.chars().next()),
                    KeyCode::Char(c) if !matches!(c, 'j' | 'k') => Some(c),
                    _ => None,
                };
                if let Some(key) = shortcut {
                    self.dispatch(key);
                    return;
                }
                position.navigate(&menu, key.code);
            }
        }
        self.overlay = Some(overlay);
    }
}

#[cfg(test)]
mod tests;
