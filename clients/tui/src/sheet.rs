//! Split list and inspector. The same rows and commands drive narrow terminals,
//! the full screen reader, contextual help, filtering and keyboard dispatch.

use crate::{navigation::Cursor, theme::Ink};
use airstrike_sdk::{Light, display_text};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

mod table;
pub use table::{Mark, Table, TableRow};

#[derive(Debug, Clone, Copy, Default)]
pub enum Tone {
    #[default]
    Normal,
    Muted,
    Accent,
    Good,
    Warn,
    Fail,
    Idle,
    Live,
}

impl Tone {
    pub fn style(self, ink: Ink) -> Style {
        match self {
            Self::Normal => Style::default(),
            Self::Muted => ink.muted,
            Self::Accent => ink.title,
            Self::Good => ink.good,
            Self::Warn => ink.warn,
            Self::Fail => ink.fail,
            Self::Idle => ink.idle,
            Self::Live => ink.live,
        }
    }
}

impl From<Light> for Tone {
    fn from(light: Light) -> Self {
        match light {
            Light::Red => Tone::Fail,
            Light::Green => Tone::Good,
            Light::Yellow => Tone::Warn,
            Light::Blue => Tone::Live,
            Light::White => Tone::Idle,
            Light::Dash => Tone::Muted,
        }
    }
}

pub fn inline(value: &str) -> String {
    display_text(value).replace(['\n', '\t'], " ")
}

pub struct Button<C> {
    pub key: char,
    pub label: String,
    pub action: C,
    pub disabled: Option<&'static str>,
}

impl<C> Button<C> {
    pub fn new(key: char, label: impl Into<String>, action: C) -> Self {
        Self {
            key,
            label: inline(&label.into()),
            action,
            disabled: None,
        }
    }

    pub fn require(mut self, allowed: bool, reason: &'static str) -> Self {
        if !allowed && self.disabled.is_none() {
            self.disabled = Some(reason);
        }
        self
    }

    pub fn hint(&self) -> String {
        let key = if self.key == '\n' {
            "Enter".to_owned()
        } else {
            self.key.to_string()
        };
        format!("{key} {}", self.label)
    }
}

pub struct Row<C> {
    pub id: String,
    pub title: String,
    pub note: String,
    excerpt: Option<String>,
    pub status: String,
    pub lights: Vec<(Light, bool)>,
    pub tone: Tone,
    pub detail: String,
    pub actions: Vec<Button<C>>,
}

impl<C> Row<C> {
    pub fn new(id: impl ToString, title: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            id: id.to_string(),
            title: inline(&title.into()),
            note: inline(&note.into()),
            excerpt: None,
            status: String::new(),
            lights: Vec::new(),
            tone: Tone::Normal,
            detail: String::new(),
            actions: vec![],
        }
    }

    pub fn badge(mut self, tone: Tone, status: impl Into<String>) -> Self {
        self.status = inline(&status.into());
        if self.note == self.status {
            self.note.clear();
        }
        self.tone = tone;
        self
    }

    /// Long messages need only a short excerpt in the list. Keep the full
    /// searchable body in the reader without repeating the list preview.
    pub fn excerpt(mut self, text: &str) -> Self {
        let end = text.char_indices().nth(160).map(|(end, _)| end);
        self.excerpt = Some(match end {
            Some(end) => format!("{}…", inline(&text[..end])),
            None => inline(text),
        });
        self
    }

    fn inspection(&self) -> String {
        let heading = [self.note.as_str(), self.status.as_str()]
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        [heading.as_str(), self.detail.trim_matches('\n')]
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn detail(mut self, text: impl Into<String>) -> Self {
        self.detail = display_text(&text.into()).replace('\t', "    ");
        self
    }

    pub fn button(mut self, button: Button<C>) -> Self {
        self.actions.push(button);
        self
    }

    pub fn action(self, key: char, label: impl Into<String>, command: C) -> Self {
        self.button(Button::new(key, label, command))
    }

    pub fn open(self, label: impl Into<String>, command: C) -> Self {
        self.action('\n', label, command)
    }
}

pub struct Sheet<C> {
    pub title: String,
    pub subtitle: String,
    pub empty: String,
    pub rows: Vec<Row<C>>,
    pub actions: Vec<Button<C>>,
    pub legend: Vec<(Tone, &'static str)>,
    pub table: Option<Table>,
    pub total: usize,
}

impl<C> Sheet<C> {
    pub fn new(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        empty: impl Into<String>,
    ) -> Self {
        Self {
            title: inline(&title.into()),
            subtitle: inline(&subtitle.into()),
            empty: display_text(&empty.into()),
            rows: vec![],
            actions: vec![],
            legend: vec![],
            table: None,
            total: 0,
        }
    }

    pub fn action(&mut self, key: char, label: impl Into<String>, command: C) {
        self.actions.push(Button::new(key, label, command));
    }

    pub fn push(&mut self, row: Row<C>) {
        self.rows.push(row);
        self.total += 1;
    }

    pub fn filter(&mut self, query: &str) {
        self.total = self.rows.len();
        if query.is_empty() {
            return;
        }
        let query = query.to_lowercase();
        self.rows.retain(|row| {
            // A matrix selection must stay stable when moving horizontally.
            if self.table.is_some() {
                let text = row.title.to_lowercase();
                return query.split_whitespace().all(|token| text.contains(token));
            }
            let text = format!(
                "{} {} {} {} {}",
                row.title, row.note, row.status, row.id, row.detail
            )
            .to_lowercase();
            query.split_whitespace().all(|token| text.contains(token))
        });
        self.empty = "No matches. Press Esc to clear the filter.".into();
    }

    pub fn keys(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row.id.as_str()).collect()
    }

    pub fn selected(&self, cursor: &Cursor) -> Option<&Row<C>> {
        self.rows.get(cursor.selected(&self.keys())?)
    }

    pub fn commands(&self, cursor: &Cursor) -> impl Iterator<Item = &Button<C>> {
        self.selected(cursor)
            .into_iter()
            .flat_map(|row| row.actions.iter())
            .chain(&self.actions)
    }
}

#[derive(Default)]
pub struct Position {
    pub cursor: Cursor,
    /// Anchor on the column ID, so a refresh cannot redirect a cell edit.
    pub column: Option<String>,
    pub filter: String,
    pub matrix_offset: usize,
    pub fullscreen: bool,
    pub detail_scroll: u16,
    pub page_size: usize,
}

impl Position {
    pub fn navigate<C>(&mut self, sheet: &Sheet<C>, key: KeyCode) -> bool {
        match key {
            KeyCode::Char('i') if sheet.selected(&self.cursor).is_some() => {
                self.fullscreen = !self.fullscreen
            }
            KeyCode::Esc if self.fullscreen => self.fullscreen = false,
            KeyCode::Esc if !self.filter.is_empty() => self.search(String::new()),
            KeyCode::Right => self.detail_scroll = self.detail_scroll.saturating_add(3),
            KeyCode::Left => self.detail_scroll = self.detail_scroll.saturating_sub(3),
            key if self.fullscreen => {
                return scroll(&mut self.detail_scroll, key, self.page_size as u16);
            }
            key => {
                if !self.cursor.navigate(&sheet.keys(), self.page_size, key) {
                    return false;
                }
                self.detail_scroll = 0;
            }
        }
        true
    }

    pub fn search(&mut self, query: String) {
        self.filter = query;
        self.cursor.reset();
        self.detail_scroll = 0;
        self.fullscreen = false;
    }
}

pub fn scroll(offset: &mut u16, key: KeyCode, page: u16) -> bool {
    *offset = match key {
        KeyCode::Up | KeyCode::Char('k') => offset.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => offset.saturating_add(1),
        KeyCode::PageUp => offset.saturating_sub(page),
        KeyCode::PageDown => offset.saturating_add(page),
        KeyCode::Home => 0,
        KeyCode::End => u16::MAX,
        _ => return false,
    };
    true
}

pub fn reader(frame: &mut Frame, area: Rect, ink: Ink, title: &str, text: &str, offset: &mut u16) {
    if area.is_empty() {
        return;
    }
    let framed = area.width > 3 && area.height > 3;
    let block = if framed {
        Block::new()
            .borders(Borders::ALL)
            .style(ink.panel)
            .border_style(ink.border)
            .title(Line::styled(format!(" {} ", inline(title)), ink.title))
    } else {
        Block::new().style(ink.panel)
    };
    let content = block.inner(area);
    let paragraph = Paragraph::new(display_text(text)).wrap(Wrap { trim: false });
    let lines = paragraph
        .line_count(content.width)
        .min(usize::from(u16::MAX)) as u16;
    *offset = (*offset).min(lines.saturating_sub(content.height));
    let block = if framed && lines > content.height {
        block.title_bottom(
            Line::styled(
                format!(" {}–{} / {lines} ", *offset + 1, *offset + content.height),
                ink.muted,
            )
            .right_aligned(),
        )
    } else {
        block
    };
    frame.render_widget(block, area);
    frame.render_widget(paragraph.scroll((*offset, 0)), content);
}

pub fn render<C>(frame: &mut Frame, area: Rect, ink: Ink, sheet: &Sheet<C>, pos: &mut Position) {
    if area.width < 14 || area.height < 4 {
        return;
    }
    let mut y = area.y;
    let keys = sheet.keys();
    let n = pos.cursor.selected(&keys);
    let counter = if !pos.filter.is_empty() {
        format!(
            "  {} of {} · /{}",
            keys.len(),
            sheet.total,
            inline(&pos.filter)
        )
    } else if !keys.is_empty() {
        format!("  {} / {}", n.map_or(0, |i| i + 1), keys.len())
    } else {
        String::new()
    };
    frame.render_widget(
        Line::from(vec![
            Span::styled(inline(&sheet.title), ink.title),
            Span::styled(counter, ink.muted),
        ]),
        Rect::new(area.x, y, area.width, 1),
    );
    y += 1;
    if !sheet.subtitle.is_empty() {
        frame.render_widget(
            Line::styled(inline(&sheet.subtitle), ink.muted),
            Rect::new(area.x, y, area.width, 1),
        );
        y += 1;
    }
    if !sheet.legend.is_empty() {
        let line = Line::from(
            sheet
                .legend
                .iter()
                .map(|(tone, text)| Span::styled(*text, tone.style(ink)))
                .collect::<Vec<_>>(),
        );
        let legend = Paragraph::new(line).wrap(Wrap { trim: true });
        let height =
            (legend.line_count(area.width) as u16).min(area.bottom().saturating_sub(y + 1));
        frame.render_widget(legend, Rect::new(area.x, y, area.width, height));
        y += height;
    }
    let body = Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y));
    if body.is_empty() {
        return;
    }
    if keys.is_empty() {
        frame.render_widget(
            Paragraph::new(display_text(&sheet.empty))
                .style(ink.muted)
                .wrap(Wrap { trim: true }),
            body,
        );
        return;
    }
    if !pos.fullscreen
        && let Some(table) = &sheet.table
    {
        table.render(frame, body, ink, sheet, pos);
        return;
    }
    let (list, detail) = if pos.fullscreen && n.is_some() {
        (Rect::default(), body)
    } else if area.width >= 87 {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)])
                .spacing(1)
                .areas(body);
        (left, right)
    } else if body.height >= 11 {
        let [top, bottom] =
            Layout::vertical([Constraint::Percentage(52), Constraint::Percentage(48)]).areas(body);
        (top, bottom)
    } else {
        (body, Rect::default())
    };
    pos.page_size = usize::from(if list.is_empty() {
        detail.height.saturating_sub(2)
    } else {
        list.height
    });
    if !list.is_empty() {
        let (_, visible) = pos.cursor.window(&keys, pos.page_size);
        for (line, index) in visible.enumerate() {
            let row = &sheet.rows[index];
            let rect = Rect::new(list.x, list.y + line as u16, list.width, 1);
            let focus = n == Some(index);
            let style = if focus { ink.focus } else { ink.base };
            frame.render_widget(Block::new().style(style), rect);
            let status = inline(&row.status);
            let badge_width = (status.width().min(usize::from(rect.width / 2))) as u16;
            let width = rect.width.saturating_sub(badge_width + 1);
            let mut spans = vec![Span::styled(
                if focus { "› " } else { "  " },
                if focus { style } else { ink.muted },
            )];
            for &(light, active) in &row.lights {
                spans.push(Span::styled(light.symbol(), Tone::from(light).style(ink)));
                spans.push(if light == Light::Red && active {
                    Span::styled("▶", ink.live)
                } else {
                    Span::raw(" ")
                });
            }
            spans.extend([
                Span::raw(inline(&row.title)),
                Span::raw("  "),
                Span::styled(
                    inline(row.excerpt.as_deref().unwrap_or(&row.note)),
                    if focus { style } else { ink.muted },
                ),
            ]);
            frame.render_widget(Line::from(spans), Rect::new(rect.x, rect.y, width, 1));
            if badge_width > 0 {
                frame.render_widget(
                    Line::styled(status, row.tone.style(ink)),
                    Rect::new(rect.right() - badge_width, rect.y, badge_width, 1),
                );
            }
        }
    }
    if !detail.is_empty()
        && let Some(row) = n.and_then(|i| sheet.rows.get(i))
    {
        reader(
            frame,
            detail,
            ink,
            &row.title,
            &row.inspection(),
            &mut pos.detail_scroll,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Depth;
    use airstrike_sdk::Theme;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn long_messages_have_one_inert_searchable_body_and_a_bounded_list_preview() {
        let mut sheet: Sheet<()> = Sheet::new("Messages", "", "");
        let text = format!("A line\n{}\x1btail", "λ".repeat(200));
        let row = Row::new("1", "Agent", "completed")
            .excerpt(&text)
            .badge(Tone::Muted, "completed")
            .detail(&text);
        let excerpt = row.excerpt.as_deref().unwrap();
        assert_eq!(excerpt.chars().count(), 161);
        assert!(excerpt.ends_with('…') && !excerpt.contains('\n'));
        assert_eq!(
            row.inspection(),
            format!("completed\n\n{}", display_text(&text))
        );
        sheet.push(row);
        sheet.filter("tail");
        assert_eq!(sheet.rows.len(), 1);
    }

    fn setup() -> Sheet<u32> {
        let mut sheet = Sheet::new("Cases", "Project", "Empty");
        sheet.push(Row::new("a", "Read", "local").open("Inspect", 1));
        sheet.push(
            Row::new("b", "Write", "ssh")
                .detail("failed \u{1b}[2J\rpass\n".repeat(40))
                .badge(Tone::Fail, "× FAIL")
                .open("Inspect", 2),
        );
        sheet.action('s', "Start", 3);
        sheet
    }

    #[test]
    fn filter_matches_all_terms_including_inspector_and_scopes_commands() {
        let mut sheet = setup();
        sheet.filter("ssh failed");
        assert_eq!(sheet.total, 2);
        assert_eq!(sheet.keys(), ["b"]);
        assert_eq!(
            sheet
                .commands(&Cursor::default())
                .map(|cmd| cmd.action)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        sheet.filter("no matches");
        assert_eq!(
            sheet
                .commands(&Cursor::default())
                .map(|cmd| cmd.action)
                .collect::<Vec<_>>(),
            [3]
        );
    }

    #[test]
    fn compact_and_wide_reader_are_keyboard_accessible_and_inert() {
        let sheet = setup();
        for size in [(40, 10), (80, 24), (120, 32)] {
            let mut position = Position::default();
            let mut terminal = Terminal::new(TestBackend::new(size.0, size.1)).unwrap();
            let ink = Ink::new(Theme::MaterialLight, Depth::Mono);
            let mut draw = |pos: &mut Position| {
                terminal
                    .draw(|f| render(f, f.area(), ink, &sheet, pos))
                    .unwrap();
                terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>()
            };
            position.navigate(&sheet, KeyCode::Down);
            assert!(draw(&mut position).contains("× FAIL"));
            position.navigate(&sheet, KeyCode::Char('i'));
            let text = draw(&mut position);
            assert!(text.contains("failed �[2J�pass"));
            assert!(!text.contains('\u{1b}'));
            position.navigate(&sheet, KeyCode::End);
            draw(&mut position);
            assert!(position.detail_scroll > 0 && position.detail_scroll < u16::MAX);
            position.navigate(&sheet, KeyCode::Esc);
            assert!(!position.fullscreen);
            assert_eq!(sheet.selected(&position.cursor).unwrap().id, "b");
        }
    }

    #[test]
    fn dynamically_updated_titles_are_inert_and_a_two_line_reader_can_scroll() {
        let mut sheet = setup();
        sheet.title = "Updated\x1b[2J".into();
        sheet.subtitle = "Worker\u{202e}text".into();
        sheet.rows[0].note = "Step\x07".into();
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        let mut position = Position::default();
        let ink = Ink::new(Theme::MaterialDark, Depth::TrueColor);
        let mut offset = u16::MAX;
        terminal
            .draw(|frame| {
                render(frame, Rect::new(0, 0, 40, 6), ink, &sheet, &mut position);
                reader(
                    frame,
                    Rect::new(0, 6, 40, 2),
                    ink,
                    "Details",
                    "one\ntwo\nthree",
                    &mut offset,
                );
            })
            .unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(screen.contains("Updated�[2J") && screen.contains("Worker�text"));
        assert!(screen.contains("Step�") && screen.contains("three"));
        assert_eq!(offset, 1);
    }
}
