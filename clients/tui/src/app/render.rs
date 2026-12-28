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
                if let Some(dialog) = &mut self.dialog {
                    dialog.form.render(frame, content, ink);
                } else {
                    let main = if self.work.store.detail.is_some()
                        && area.width >= 112
                        && area.height >= 20
                    {
                        let [sidebar, main] =
                            Layout::horizontal([Constraint::Length(22), Constraint::Min(1)])
                                .spacing(1)
                                .areas(content);
                        self.sidebar(frame, sidebar, ink);
                        main
                    } else {
                        content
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
            // Show the recipient before asking for a token. Never echo an
            // unvalidated URL, path credentials, or a query string.
            url::Url::parse(&self.server)
                .ok()
                .filter(|url| matches!(url.scheme(), "https" | "http"))
                .map_or_else(
                    || " Invalid server origin".to_owned(),
                    |url| format!(" {}", url.origin().ascii_serialization()),
                )
        };
        let theme = format!("{}  ", self.theme);
        let [info, theme_area] = Layout::horizontal([
            Constraint::Min(1),
            Constraint::Length(if area.width < 62 {
                0
            } else {
                theme.width() as u16
            }),
        ])
        .areas(lower);
        frame.render_widget(Line::styled(subtitle, ink.muted), info);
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
            None if self.dialog.is_some() => Some(" Ctrl+T theme   Ctrl+C quit"),
            None if self.work.route.position.fullscreen => {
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
            for button in self
                .work
                .sheet
                .commands(&self.work.route.position.cursor)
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
        } else if !self.work.notice.1.is_empty() {
            (self.work.notice.0, self.work.notice.1.as_str())
        } else if self.dialog.is_some() {
            (Tone::Muted, "Only the theme is stored on this device.")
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
