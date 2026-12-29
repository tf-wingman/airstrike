//! A full-width table with pinned dimensions. Keep markers sparse, since an
//! empty table can declare thousands of rows and columns independently.
use super::*;
use ratatui::style::Modifier;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub struct Mark {
    pub symbol: &'static str,
    pub tone: Tone,
    pub active_failure: bool,
}

impl Mark {
    pub fn new(symbol: &'static str, tone: Tone) -> Self {
        Self {
            symbol,
            tone,
            active_failure: false,
        }
    }
}

pub struct TableRow {
    pub dimensions: Vec<String>,
    pub marks: HashMap<usize, Mark>,
}

pub struct Table {
    pub dimensions: Vec<String>,
    /// Ordered pairs of stable IDs and display names.
    pub columns: Vec<(String, String)>,
    pub selected: Option<usize>,
    pub default_mark: Mark,
    pub rows: HashMap<String, TableRow>,
}

impl Table {
    pub fn new(
        dimensions: Vec<String>,
        columns: Vec<(String, String)>,
        selected: Option<&str>,
        default_mark: Mark,
    ) -> Self {
        let selected = match selected {
            Some(key) => columns.iter().position(|(id, _)| id == key),
            None => (!columns.is_empty()).then_some(0),
        };
        Self {
            dimensions,
            columns,
            selected,
            default_mark,
            rows: HashMap::new(),
        }
    }

    pub fn column(&self, step: isize) -> Option<&str> {
        let index = self
            .selected
            .unwrap_or(0)
            .saturating_add_signed(step)
            .min(self.columns.len().saturating_sub(1));
        self.columns.get(index).map(|(key, _)| key.as_str())
    }

    fn dimensions(&self, width: usize) -> Vec<usize> {
        // Reserve space for at least one selectable action on a small terminal.
        let available = width * 3 / 5;
        let mut widths = self
            .dimensions
            .iter()
            .take(available / 3)
            .map(|name| (name.width() + 1).clamp(3, 20))
            .collect::<Vec<_>>();
        for row in self.rows.values() {
            for (width, value) in widths.iter_mut().zip(&row.dimensions) {
                *width = (*width).max((value.width() + 1).min(20));
            }
        }
        // Shrink the widest columns first, preserving short values like OS.
        while widths.iter().sum::<usize>() > available {
            let Some(max) = widths.iter_mut().max() else {
                break;
            };
            *max -= 1;
        }
        widths
    }

    pub(super) fn render<C>(
        &self,
        frame: &mut Frame,
        area: Rect,
        ink: Ink,
        sheet: &Sheet<C>,
        pos: &mut Position,
    ) {
        let keys = sheet.keys();
        let height = usize::from(area.height);
        let header = usize::from(height >= 2);
        let footer = if height >= 6 { 2 } else { 0 };
        pos.page_size = height - header - footer;
        let (selected, rows) = pos.cursor.window(&keys, pos.page_size);
        let width = usize::from(area.width).saturating_sub(3);
        let dims = self.dimensions(width);
        let split = dims.iter().sum::<usize>();
        let available = width - split;
        let natural = self
            .columns
            .iter()
            .map(|(_, label)| label.width() + 1)
            .max()
            .unwrap_or(5);
        let col_width = (available / self.columns.len().max(1))
            .clamp(6, natural.clamp(7, 14))
            .min(available);
        let count = (available / col_width).min(self.columns.len());
        let start = self
            .selected
            .unwrap_or(0)
            .saturating_sub(count / 2)
            .min(self.columns.len() - count);
        let visible = start..start + count;
        let line = |y, x: usize, w: usize| Rect::new(area.x + x as u16, y, w as u16, 1);
        for index in 0..rows.len() + header {
            let y = area.y + index as u16;
            let row_i = index.checked_sub(header).map(|i| rows.start + i);
            let focus = row_i.is_some() && row_i == selected;
            let cells = row_i.and_then(|i| self.rows.get(&sheet.rows[i].id));
            let style = if focus {
                ink.focus
            } else if row_i.is_none() {
                ink.panel
            } else {
                ink.base
            };
            frame.render_widget(Block::new().style(style), line(y, 0, width + 3));
            if focus {
                frame.render_widget(Line::styled("›", ink.title), line(y, 0, 1));
            }
            let mut x = 1;
            for (w, value) in dims
                .iter()
                .zip(cells.map_or(&self.dimensions, |row| &row.dimensions))
            {
                let value = inline(value);
                let label = if value.width() >= *w {
                    Line::from(format!("{}…", clip(&value, w - 2)))
                } else {
                    Line::from(value)
                };
                frame.render_widget(label, line(y, x, w - 1));
                x += w;
            }
            let divider = if row_i.is_none() && start != 0 {
                "‹"
            } else {
                "│"
            };
            frame.render_widget(Line::styled(divider, ink.muted), line(y, x, 1));
            x += 1;
            for c in visible.clone() {
                let current = self.selected == Some(c);
                let rect = line(y, x, col_width);
                let mut label = if let Some(cells) = cells {
                    let mark = cells.marks.get(&c).unwrap_or(&self.default_mark);
                    let mut spans = vec![Span::styled(mark.symbol, mark.tone.style(ink))];
                    if mark.active_failure {
                        spans.push(Span::styled("▶", ink.live))
                    }
                    if current && focus {
                        spans.insert(0, Span::styled("[", ink.title));
                        spans.push(Span::styled("]", ink.title));
                    }
                    Line::from(spans)
                } else {
                    let name = inline(&self.columns[c].1);
                    let name = if name.width() >= col_width {
                        format!("{}…", clip(&name, col_width - 2))
                    } else {
                        name
                    };
                    Line::styled(name, if current { ink.badge } else { ink.title })
                };
                if focus && current {
                    label = label.style(ink.focus.add_modifier(Modifier::BOLD));
                }
                frame.render_widget(label.centered(), rect);
                x += col_width;
            }
            if row_i.is_none() && visible.end < self.columns.len() {
                frame.render_widget(Line::styled("›", ink.title), line(y, x, 1));
            }
        }
        if footer > 0
            && let Some(row) = selected.and_then(|i| sheet.rows.get(i))
        {
            frame.render_widget(
                Line::styled(inline(&row.note), row.tone.style(ink)),
                line(area.bottom() - 2, 0, width + 3),
            );
            frame.render_widget(
                Line::styled(inline(&row.title), ink.muted),
                line(area.bottom() - 1, 0, width + 3),
            );
        }
    }
}

/// Clip labels by terminal cells, preserving the spacing of wide text.
fn clip(value: &str, width: usize) -> String {
    let mut available = width;
    value
        .chars()
        .take_while(|ch| {
            let w = unicode_width::UnicodeWidthChar::width(*ch).unwrap_or(0);
            if w > available {
                return false;
            }
            available -= w;
            true
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Depth;
    use airstrike_sdk::Theme;
    use ratatui::{Terminal, backend::TestBackend};

    fn setup() -> Sheet<()> {
        let mut sheet = Sheet::new("Table", "", "");
        let mut table = Table::new(
            vec!["OS".into(), "Method".into(), "FS".into()],
            (0..10).map(|i| (i.to_string(), format!("Op{i}"))).collect(),
            Some("9"),
            Mark::new("?", Tone::Muted),
        );
        for (idx, os) in ["Linux", "FreeBSD"].iter().enumerate() {
            let mark = if idx == 0 {
                Mark {
                    symbol: "×",
                    tone: Tone::Fail,
                    active_failure: true,
                }
            } else {
                Mark::new("✓", Tone::Good)
            };
            table.rows.insert(
                os.to_string(),
                TableRow {
                    dimensions: vec![os.to_string(), "AES".into(), "ext4".into()],
                    marks: HashMap::from([(9, mark)]),
                },
            );
            sheet.push(Row::new(os, *os, "Focus"));
        }
        sheet.table = Some(table);
        sheet
    }
    #[test]
    fn compact_grid_keeps_the_focused_action_and_leading_dimensions_visible() {
        let sheet = setup();
        let table = sheet.table.as_ref().unwrap();
        assert_eq!(table.column(1), Some("9"));
        assert_eq!(table.column(-1), Some("8"));
        assert_eq!(table.column(-30), Some("0"));
        for width in [32, 48, 120] {
            let mut terminal = Terminal::new(TestBackend::new(width, 16)).unwrap();
            let ink = Ink::new(Theme::MaterialDark, Depth::Mono);
            let mut pos = Position::default();
            terminal
                .draw(|f| render(f, f.area(), ink, &sheet, &mut pos))
                .unwrap();
            let text = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            assert!(
                text.contains("OS") && text.contains("FS") && text.contains("Op9"),
                "{text}"
            );
            assert!(text.contains("[×▶]") && text.contains('✓'));
            if width > 32 {
                assert!(text.contains("Linux") && text.contains("ext4"));
            }
        }
    }

    #[test]
    fn filtering_does_not_reassign_markers_and_terminal_escapes_are_inert() {
        let mut sheet = setup();
        let table = sheet.table.as_mut().unwrap();
        table.rows.get_mut("FreeBSD").unwrap().dimensions[0] = "悪\x1b[2J".into();
        table.columns[9].1 = "\x1b[2J".into();
        sheet.filter("FreeBSD");
        let mut terminal = Terminal::new(TestBackend::new(77, 12)).unwrap();
        let ink = Ink::new(Theme::MaterialDark, Depth::Basic);
        let mut pos = Position::default();
        terminal
            .draw(|f| render(f, f.area(), ink, &sheet, &mut pos))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(text.contains("[✓]") && text.contains('�'));
        assert!(!text.contains('×') && !text.contains('\x1b'));
        assert_eq!(clip("a低b", 2), "a");
    }
}
