use super::*;
use crate::{sheet::inline, theme::Ink};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Margin, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

impl App {
    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let ink = Ink::new(self.theme, self.depth);
        frame.render_widget(Block::new().style(ink.base), area);
        if area.width < 32 || area.height < 10 {
            frame.render_widget(
                Paragraph::new("AirStrike needs at least 32 columns × 10 rows.")
                    .wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(6),
            Constraint::Length(2),
        ])
        .areas(area);
        self.header(frame, header, ink);
        let content = body.inner(Margin {
            horizontal: 1,
            vertical: 0,
        });
        match self.overlay.as_ref() {
            Some(Overlay::Commands(_)) => {
                let menu = self.actions();
                if let Some(Overlay::Commands(position)) = &mut self.overlay {
                    sheet::render(frame, content, ink, &menu, position);
                }
            }
            Some(_) => {
                if let Some(
                    Overlay::Reader {
                        title,
                        text,
                        offset,
                    }
                    | Overlay::Confirm {
                        title,
                        text,
                        offset,
                        ..
                    },
                ) = &mut self.overlay
                {
                    sheet::reader(frame, content, ink, title, text, offset);
                }
            }
            None => {
                if let Some(dialog) = &mut self.dialog
                    && !matches!(dialog.purpose, Purpose::Chat(..))
                {
                    dialog.form.render(frame, content, ink);
                } else {
                    let main = self.chat_panel(frame, content, ink);
                    let main = if self.work.store.detail.is_some()
                        && main.width >= 110
                        && area.height >= 20
                        && self.work.sheet.table.is_none()
                    {
                        let [sidebar, main] =
                            Layout::horizontal([Constraint::Length(22), Constraint::Min(1)])
                                .spacing(1)
                                .areas(main);
                        self.sidebar(frame, sidebar, ink);
                        main
                    } else {
                        main
                    };
                    sheet::render(
                        frame,
                        main,
                        ink,
                        &self.work.sheet,
                        &mut self.work.route.position,
                    );
                }
            }
        }
        self.footer(frame, footer, ink);
    }

    fn chat_panel(&mut self, frame: &mut Frame, area: Rect, ink: Ink) -> Rect {
        let chat = &mut self.work.chat;
        if !chat.visible {
            return area;
        }
        let (main, conversation) = if area.width >= 78 {
            // Give the chat enough space for a prompt without obscuring the table.
            let width = (area.width.saturating_mul(2) / 5).clamp(34, 64);
            let [main, right] = Layout::horizontal([Constraint::Min(1), Constraint::Length(width)])
                .spacing(1)
                .areas(area);
            let block = Block::new()
                .borders(Borders::LEFT)
                .border_style(if chat.focused { ink.title } else { ink.border });
            let inner = block.inner(right);
            frame.render_widget(block, right);
            (main, inner)
        } else if chat.focused {
            (Rect::default(), area)
        } else {
            return area;
        };
        let history = if let Some(Dialog {
            form,
            purpose: Purpose::Chat(_, view),
            ..
        }) = &mut self.dialog
        {
            let label = Paragraph::new(chat::context_label(view))
                .style(ink.title)
                .wrap(Wrap { trim: true });
            let lines = (label.line_count(conversation.width).min(4) as u16)
                .min(conversation.height.saturating_sub(6));
            let available = conversation.height - lines;
            let input = if available >= 16 {
                (available / 2).clamp(9, 14)
            } else {
                available
            };
            let [history, context, composer] = Layout::vertical([
                Constraint::Min(0),
                Constraint::Length(lines),
                Constraint::Length(input),
            ])
            .areas(conversation);
            frame.render_widget(label, context);
            form.render(frame, composer, ink);
            history
        } else {
            conversation
        };
        if !history.is_empty() {
            sheet::render(frame, history, ink, &chat.sheet, &mut chat.position);
        }
        main
    }

    fn header(&self, frame: &mut Frame, area: Rect, ink: Ink) {
        let [top, lower] =
            Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
        frame.render_widget(Block::new().style(ink.panel), area);
        let queue = &self.work.queue;
        let (status, style) = if queue.uncertain.is_some() {
            ("! Uncertain", ink.warn)
        } else if queue.busy() {
            ("▶ Sending", ink.live)
        } else if self.client.is_none() {
            ("Sign in", ink.muted)
        } else if queue.stale {
            ("! Stale", ink.warn)
        } else if self.work.session.me.is_none() {
            ("Connecting", ink.live)
        } else if queue.loading() {
            ("Syncing", ink.live)
        } else {
            ("Connected", ink.good)
        };
        let status_width = status.width() as u16 + 2;
        let [brand, context, connection] = Layout::horizontal([
            Constraint::Length(11),
            Constraint::Min(1),
            Constraint::Length(status_width),
        ])
        .areas(top);
        frame.render_widget(Line::styled(" AIRSTRIKE ", ink.badge), brand);
        frame.render_widget(Line::styled(format!(" {status} "), style), connection);
        let target = self.work.store.detail.as_ref().map(|d| &d.target);
        let title = if let Some(target) = target {
            format!(
                " {}{}",
                inline(&target.name),
                if target.archived { " · Archived" } else { "" }
            )
        } else if let Some(me) = &self.work.session.me {
            format!(" {}", inline(&me.name))
        } else {
            " Test console".into()
        };
        frame.render_widget(
            Line::styled(title, ink.base.add_modifier(Modifier::BOLD)),
            context,
        );
        let subtitle = if let Some(target) = target {
            format!(
                " {} · r{} · {}",
                target.access,
                target.revision,
                inline(crate::views::source_revision(&target.source_revision))
            )
        } else {
            // Show only the validated origin before asking for a token.
            format!(" {}", self.origin)
        };
        let theme = format!("{}  ", self.theme);
        let [info, toggle, theme_area] = Layout::horizontal([
            Constraint::Min(1),
            Constraint::Length(if target.is_some() { 10 } else { 0 }),
            Constraint::Length(if area.width < 62 {
                0
            } else {
                theme.width() as u16
            }),
        ])
        .areas(lower);
        frame.render_widget(Line::styled(subtitle, ink.muted), info);
        let chat = &self.work.chat;
        let hint = if self.overlay.is_none() && self.chat_context().is_some() {
            " F4 View "
        } else if self.dialog.is_some() || self.overlay.is_some() {
            ""
        } else if chat.visible {
            " c Hide "
        } else {
            " c Chat "
        };
        frame.render_widget(
            Line::styled(hint, if chat.focused { ink.badge } else { ink.title }),
            toggle,
        );
        frame.render_widget(Line::styled(theme, ink.muted), theme_area);
    }

    fn sidebar(&self, frame: &mut Frame, area: Rect, ink: Ink) {
        frame.render_widget(
            Block::new()
                .borders(Borders::RIGHT)
                .style(ink.panel)
                .border_style(ink.border),
            area,
        );
        let item = |line| Rect::new(area.x, area.y + line, area.width - 1, 1);
        frame.render_widget(Line::styled(" WORKSPACES", ink.muted), item(0));
        for (i, ws) in Workspace::ALL.into_iter().enumerate() {
            let selected = self.work.route.page.workspace() == ws;
            let label = format!(
                "{}{} {}",
                if selected { "›" } else { " " },
                ws.digit(),
                ws.label()
            );
            let rect = item(i as u16 + 2);
            if selected {
                frame.render_widget(Block::new().style(ink.focus), rect);
            }
            frame.render_widget(
                Line::styled(label, if selected { ink.focus } else { ink.muted }),
                rect,
            );
        }
        frame.render_widget(
            Line::styled(" t Switch Target", ink.title),
            item(area.height - 3),
        );
        frame.render_widget(
            Line::styled(" T Change theme", ink.muted),
            item(area.height - 2),
        );
    }

    fn footer(&self, frame: &mut Frame, area: Rect, ink: Ink) {
        let [actions, notice] =
            Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
        frame.render_widget(Block::new().style(ink.panel), area);
        let fixed = match self.overlay {
            Some(Overlay::Commands(_)) => Some(" ↑ ↓ select   Enter use   Esc close"),
            Some(Overlay::Reader { .. }) => Some(" ↑ ↓ scroll   PgUp/PgDn page   Esc close"),
            Some(Overlay::Confirm { .. }) => Some(" y confirm   n / Esc cancel   ↑ ↓ review"),
            None if self.chat_context().is_some() => {
                Some(" F4 selection   F6 pause draft   Ctrl+C quit")
            }
            None if self.dialog.is_some() => Some(" Ctrl+T theme   Ctrl+C quit"),
            None if self.work.active_view().1.fullscreen => {
                Some(" ↑ ↓ scroll   PgUp/PgDn page   Esc return")
            }
            _ => None,
        };
        if let Some(text) = fixed {
            frame.render_widget(Line::styled(text, ink.title), actions);
        } else {
            let mut spans = vec![
                Span::styled(" Space actions ", ink.badge),
                Span::styled(" ? help   ", ink.title),
            ];
            let mut width = 25;
            let (sheet, position) = self.work.active_view();
            for button in sheet
                .commands(&position.cursor)
                .filter(|b| b.disabled.is_none())
            {
                let hint = format!("{}   ", button.hint());
                if width + hint.width() > area.width as usize {
                    break;
                }
                width += hint.width();
                spans.push(Span::styled(hint, ink.title));
            }
            frame.render_widget(Line::from(spans), actions);
        }
        let (tone, text) = if self.work.queue.uncertain.is_some() {
            (Tone::Warn, "R reconcile · Request delivery is uncertain.")
        } else if self.work.queue.busy() {
            (
                Tone::Live,
                "Waiting for the server to acknowledge this request…",
            )
        } else if self.work.queue.stale {
            (Tone::Warn, "Stale snapshot · r reconnect · ! error details")
        } else if self.work.queue.downloading() {
            (
                Tone::Live,
                "Downloading evidence… Switching Targets cancels the download.",
            )
        } else if let Some(notice) = self.work.visible_notice() {
            notice
        } else if self.dialog.is_some() {
            (Tone::Muted, "Only the theme is stored on this device.")
        } else if self.work.chat.focused {
            (
                Tone::Muted,
                "F6 workspace   Esc close   a compose   b Agent   / filter",
            )
        } else if self.work.chat.visible {
            (
                Tone::Muted,
                "F6 chat   c hide   / filter   i inspect   Esc back",
            )
        } else if self
            .work
            .sheet
            .selected(&self.work.route.position.cursor)
            .is_none()
            && !self.work.sheet.rows.is_empty()
        {
            (
                Tone::Warn,
                "Selection changed. Use the arrow keys to choose another row.",
            )
        } else if self.work.sheet.table.is_some() {
            (
                Tone::Muted,
                "↑ ↓ configuration   ← → column   / filter   i inspect   Esc back   m matrices",
            )
        } else if self.work.store.detail.is_some() {
            (
                Tone::Muted,
                "1–0 workspaces   / filter   i inspect   ← → scroll   Esc back   t Targets   T theme   q quit",
            )
        } else {
            (
                Tone::Muted,
                "↑ ↓ move   Enter open   / filter   r refresh   T theme   q quit",
            )
        };
        frame.render_widget(
            Line::styled(format!(" {}", inline(text)), tone.style(ink)),
            notice,
        );
    }
}
