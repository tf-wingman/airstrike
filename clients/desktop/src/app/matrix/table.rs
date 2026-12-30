//! Keep parameter headers fixed while paging through operation columns.
//! A row and a column refer to the original matrix indices, even under a filter.
use super::*;
use airstrike_sdk::{Palette, SpecGrid, column_label, intent_label};
use egui::{
    Align2, Color32, FontId, Rect, Role, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2,
};

const HEADER: f32 = 46.;
const ROW: f32 = 32.;

#[derive(Default)]
pub(super) struct Page {
    // Store an item index on each axis. A page number changes when opening
    // chat or while a write temporarily hides the bulk-edit toolbar.
    rows: usize,
    columns: usize,
    dimensions: usize,
    pub picking: bool,
    pinned_item: Option<(usize, Option<usize>)>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Gesture {
    Inspect(usize, usize),
    Pick(usize, Option<usize>),
    Edit(Vec<usize>, Vec<usize>, bool),
}

pub(super) struct Table<'a> {
    pub m: &'a SpecMatrix,
    pub def: &'a Definition,
    pub offset: usize,
    pub grid: &'a SpecGrid,
    pub gaps: &'a [(usize, usize)],
    pub palette: Palette,
    pub execution: bool,
    pub denial: Option<&'a str>,
    pub update: &'a str,
    pub pinned: Option<&'a ChatView>,
}

fn filter_rows(m: &SpecMatrix, query: &str) -> Vec<usize> {
    let tokens = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    m.variants
        .iter()
        .enumerate()
        .filter(|(_, v)| {
            tokens.is_empty() || {
                let label = super::super::plan::configuration(&v.config).to_lowercase();
                tokens.iter().all(|token| label.contains(token))
            }
        })
        .map(|(r, _)| r)
        .collect()
}

fn pages(ui: &mut Ui, label: &str, anchor: &mut usize, total: usize, size: usize) {
    let last = total.saturating_sub(1) / size;
    *anchor = (*anchor).min(total.saturating_sub(1));
    if last == 0 {
        return;
    }
    let index = *anchor / size;
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(index > 0, Button::new("‹"))
                .on_hover_text(format!("Previous {label}"))
                .clicked()
            {
                *anchor = (index - 1) * size;
            }
            ui.label(format!(
                "{label} {}–{} of {total}",
                index * size + 1,
                ((index + 1) * size).min(total)
            ));
            if ui
                .add_enabled(index < last, Button::new("›"))
                .on_hover_text(format!("Next {label}"))
                .clicked()
            {
                *anchor = (index + 1) * size;
            }
        });
    });
}

fn label(ui: &Ui, rect: Rect, text: &str, color: Color32, heading: bool) {
    let mut job = egui::text::LayoutJob::simple(
        display_text(text),
        FontId::proportional(if heading { 13. } else { 12.5 }),
        color,
        rect.width() - 8.,
    );
    job.wrap.max_rows = if heading { 2 } else { 1 };
    job.wrap.break_anywhere = false;
    let galley = ui.painter().layout_job(job);
    let mut position = rect.center() - galley.size() * 0.5;
    if !heading {
        position.x = rect.left() + 6.;
    }
    ui.painter()
        .with_clip_rect(rect)
        .galley(position, galley, color);
}

fn hit(ui: &Ui, rect: Rect, id: egui::Id, text: &str, checked: Option<bool>) -> bool {
    let hit = ui
        .interact(rect, id, Sense::click())
        .on_hover_text(text)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    hit.widget_info(|| match checked {
        Some(value) => WidgetInfo::selected(Role::CheckBox, true, value, text),
        None => WidgetInfo::labeled(Role::Button, true, text),
    });
    if hit.hovered() {
        ui.painter()
            .rect_filled(rect, 2, ui.visuals().hyperlink_color.gamma_multiply(0.10));
    }
    if hit.has_focus() {
        hit.show_tooltip_text(text);
        ui.painter().rect_stroke(
            rect,
            2,
            Stroke::new(1.5, ui.visuals().hyperlink_color),
            StrokeKind::Inside,
        );
    }
    hit.clicked()
}

fn checkbox(ui: &Ui, rect: Rect, palette: Palette, intent: Option<CellIntent>) {
    let pos = rect.center();
    let square = Rect::from_center_size(pos, vec2(16., 16.));
    match intent {
        Some(CellIntent::Required) => {
            ui.painter().rect_filled(square, 4, rgb(palette.accent));
            ui.painter().add(egui::Shape::line(
                vec![
                    pos + vec2(-4., 0.),
                    pos + vec2(-1., 3.),
                    pos + vec2(4., -3.),
                ],
                Stroke::new(2., rgb(palette.on_accent)),
            ));
        }
        Some(CellIntent::Off) => {
            ui.painter().rect_stroke(
                square,
                4,
                Stroke::new(1.5, rgb(palette.muted)),
                StrokeKind::Inside,
            );
        }
        status => {
            ui.painter().text(
                pos,
                Align2::CENTER_CENTER,
                if status.is_none() { "?" } else { "—" },
                FontId::proportional(15.),
                rgb(palette.muted),
            );
        }
    }
}

fn light_cell(ui: &Ui, rect: Rect, p: Palette, cell: Option<&MatrixCell>) {
    let light = cell.map_or(Light::Dash, |c| c.light);
    if light == Light::Dash {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "—",
            FontId::proportional(15.),
            rgb(p.muted),
        );
        return;
    }
    let mixed = cell.is_some_and(|v| v.obligations.len() > 1);
    let pos = rect.center() - vec2(0., if mixed { 6. } else { 0. });
    ui.painter().circle_filled(pos, 9., rgb(light.color(p)));
    if light == Light::White {
        ui.painter()
            .circle_stroke(pos, 9., Stroke::new(1., rgb(p.muted)));
    }
    let ink = if light == Light::White || rgb(p.bg).r() < 128 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    ui.painter().text(
        pos,
        Align2::CENTER_CENTER,
        light.symbol(),
        FontId::proportional(13.),
        ink,
    );
    if let Some(cell) = cell {
        if light == Light::Red && cell.active {
            ui.painter()
                .circle_filled(pos + vec2(10., -5.), 4., rgb(p.blue));
        }
        if mixed {
            let c = &cell.counts;
            let text = [
                ("✓", c.pass),
                ("×", c.fail),
                (
                    "!",
                    c.error + c.blocked + c.inconclusive + cell.missing_results,
                ),
                ("▶", c.running),
                ("○", c.not_run),
            ]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(s, n)| format!("{s}{n}"))
            .collect::<Vec<_>>()
            .join(" ");
            ui.painter().with_clip_rect(rect).text(
                rect.center() + vec2(0., 10.),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(11.),
                rgb(p.text),
            );
        }
    }
}

impl Table<'_> {
    fn editable(&self) -> bool {
        !self.execution && self.denial.is_none()
    }

    pub fn show(&self, ui: &mut Ui, filter: &mut String, page: &mut Page) -> Option<Gesture> {
        let m = self.m;
        if m.variants.is_empty() || m.columns.is_empty() {
            return None;
        }
        let mut event = None;
        let picking = page.picking;
        let width = ui.available_width().max(275.);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    TextEdit::singleline(filter)
                        .desired_width(204.)
                        .hint_text("Filter configurations"),
                )
                .changed()
            {
                page.rows = 0;
            }
            if !filter.is_empty() && ui.button("Clear").clicked() {
                filter.clear();
                page.rows = 0;
            }
            if !self.execution {
                ui.weak("? Undecided   ·   — Inapplicable");
                if !picking
                    && let Some(&(r, c)) = self.gaps.first()
                    && ui
                        .button(format!("Review {}", quantity(self.gaps.len(), "gap")))
                        .on_hover_text(
                            "Inspect required cells missing test cases or expected behaviors in this matrix.",
                        )
                        .clicked()
                {
                    event = Some(Gesture::Inspect(r, c));
                }
                if width >= 650. && !self.update.is_empty() {
                    ui.weak(self.update);
                }
            }
        });
        let rows = filter_rows(m, filter);
        if rows.is_empty() {
            ui.weak("No matching configurations.");
            return None;
        }
        let dim_size = ((width * 0.68 / 74.) as usize).max(1);
        let dim_count = m.dimensions.len().clamp(1, dim_size);
        let row_toggle = if self.editable() { 28. } else { 0. };
        let dim_width = ((width * 0.46 - row_toggle) / dim_count as f32).clamp(74., 124.);
        let fixed = row_toggle + dim_width * dim_count as f32;
        let col_size = (((width - fixed) / 62.) as usize).clamp(1, PAGE_COLUMNS);
        // Work in content coordinates so scrolling cannot change which
        // configurations belong to a page or to an edit made on that page.
        let controls = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let room = ui.clip_rect().height()
            - (ui.cursor().top() - ui.min_rect().top())
            - HEADER
            - if self.editable() || picking {
                controls
            } else {
                0.
            };
        let fit = |height: f32| ((height / ROW) as usize).clamp(2, PAGE_ROWS);
        let paged = rows.len() > fit(room)
            || m.columns.len() > col_size
            || m.dimensions.len() > dim_size
            || !filter.is_empty();
        let row_size = fit(if paged { room - controls } else { room });
        if paged {
            // Opening chat changes the number of rows and columns that fit.
            // Follow the selection on reflow, then let the user page freely.
            let pinned_item = self.pinned.and_then(|v| {
                let r = rows
                    .iter()
                    .position(|&r| m.variants[r].config == v.config)?;
                let col = m.columns.iter().position(|c| c == &v.column);
                Some((r, col))
            });
            if page.pinned_item != pinned_item {
                page.pinned_item = pinned_item;
                if let Some((row, column)) = pinned_item {
                    page.rows = row;
                    if let Some(column) = column {
                        page.columns = column;
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                pages(ui, "Rows", &mut page.rows, rows.len(), row_size);
                pages(ui, "Columns", &mut page.columns, m.columns.len(), col_size);
                pages(
                    ui,
                    "Parameters",
                    &mut page.dimensions,
                    m.dimensions.len(),
                    dim_size,
                );
                if row_size >= rows.len() && !filter.is_empty() {
                    ui.weak(format!("{} visible", rows.len()));
                }
            });
        } else {
            *page = Page {
                picking,
                ..Page::default()
            };
        }
        let first = |anchor: usize, size: usize| anchor / size * size;
        let row_start = first(page.rows, row_size);
        let col_start = first(page.columns, col_size);
        let visible = &rows[row_start..(row_start + row_size).min(rows.len())];
        let dimensions: Vec<_> = m
            .dimensions
            .iter()
            .skip(first(page.dimensions, dim_size))
            .take(dim_size)
            .collect();
        let columns: Vec<_> = (col_start..(col_start + col_size).min(m.columns.len())).collect();
        let dim_width = (fixed - row_toggle) / dimensions.len().max(1) as f32;
        let col_width = (width - fixed) / columns.len() as f32;
        let all_cols = || (0..m.columns.len()).collect::<Vec<_>>();
        if picking {
            ui.colored_label(
                ui.visuals().hyperlink_color,
                "Choose a cell or row label for chat. Esc cancels.",
            );
        } else if self.editable() {
            ui.horizontal_wrapped(|ui| {
                let scope = if filter.is_empty() { "all" } else { "matches" };
                for (name, selection) in [("page", visible), (scope, rows.as_slice())] {
                    if name == "page" && rows.len() == visible.len() {
                        continue;
                    }
                    for (caption, required) in [("Tick", true), ("Untick", false)] {
                        if ui
                            .button(format!("{caption} {name}"))
                            .on_hover_text(format!(
                                "{} rows across all {} requirement columns",
                                selection.len(),
                                m.columns.len()
                            ))
                            .clicked()
                        {
                            event = Some(Gesture::Edit(selection.to_vec(), all_cols(), required));
                        }
                    }
                }
            });
        }
        let p = self.palette;
        let height = HEADER + visible.len() as f32 * ROW;
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let id = ui.make_persistent_id(("spec-cells", &m.key, self.execution));
        let header = Rect::from_min_size(area.min, vec2(width, HEADER));
        ui.painter().rect_filled(header, 3, rgb(p.surface));
        let dimension_rect = |r: Rect, i: usize| {
            Rect::from_min_size(
                r.min + vec2(row_toggle + i as f32 * dim_width, 0.),
                vec2(dim_width, r.height()),
            )
        };
        let column_rect = |r: Rect, i: usize| {
            Rect::from_min_size(
                r.min + vec2(fixed + i as f32 * col_width, 0.),
                vec2(col_width, r.height()),
            )
        };
        for i in 0..dimensions.len().max(1) {
            let text = dimensions.get(i).map_or("Configuration", |k| {
                self.def
                    .dimensions
                    .iter()
                    .find(|v| v.key == **k)
                    .map_or(k.as_str(), |d| d.name.as_str())
            });
            let rect = dimension_rect(header, i);
            label(ui, rect, text, rgb(p.muted), true);
            ui.interact(rect, id.with(("header", i)), Sense::hover())
                .on_hover_text(text);
        }
        let labels = columns
            .iter()
            .map(|&c| column_label(self.def, &m.columns[c]))
            .collect::<Vec<_>>();
        for (i, &c) in columns.iter().enumerate() {
            let rect = column_rect(header, i);
            if !picking && self.editable() {
                let set = group_state(m, rows.iter().copied(), std::iter::once(c));
                if self.group(ui, rect, id.with(("col", c)), &labels[i], set) {
                    event = Some(Gesture::Edit(rows.clone(), vec![c], !set.all));
                }
            } else {
                ui.interact(rect, id.with(("name", c)), Sense::hover())
                    .on_hover_text(&labels[i]);
                label(ui, rect, &labels[i], rgb(p.text), true);
            }
        }
        for (ri, &r) in visible.iter().enumerate() {
            let row = &m.variants[r];
            let rect = Rect::from_min_size(
                area.min + vec2(0., HEADER + ri as f32 * ROW),
                vec2(width, ROW),
            );
            if ui.rect_contains_pointer(rect) {
                ui.painter().rect_filled(rect, 0, rgb(p.hover));
            }
            if let Some(view) = self.pinned.filter(|v| v.config == row.config) {
                let selected = if view.kind == "row" {
                    Some(rect)
                } else {
                    columns
                        .iter()
                        .position(|&c| m.columns[c] == view.column)
                        .map(|i| column_rect(rect, i))
                };
                if let Some(area) = selected {
                    let accent = rgb(p.accent);
                    ui.painter().rect(
                        area.shrink(1.),
                        3,
                        accent.gamma_multiply(0.10),
                        Stroke::new(1.5, accent),
                        StrokeKind::Inside,
                    );
                }
            }
            ui.painter()
                .hline(rect.x_range(), rect.top(), Stroke::new(1., rgb(p.border)));
            let config = super::super::plan::configuration(&row.config);
            let row_id = id.with(("row", r));
            if picking {
                let left = Rect::from_min_size(rect.min, vec2(fixed, rect.height()));
                if hit(
                    ui,
                    left,
                    row_id.with("chat"),
                    &format!("Select row · {config}"),
                    None,
                ) {
                    event = Some(Gesture::Pick(r, None));
                }
            } else if self.editable() {
                let state = group_state(m, std::iter::once(r), 0..m.columns.len());
                let toggle = Rect::from_min_size(rect.min, vec2(row_toggle, rect.height()));
                if self.group(ui, toggle, row_id, &config, state) {
                    event = Some(Gesture::Edit(vec![r], all_cols(), !state.all));
                }
            }
            for i in 0..dimensions.len().max(1) {
                let val = dimensions
                    .get(i)
                    .and_then(|k| row.config.get(*k))
                    .map_or("Base", String::as_str);
                let dim = dimension_rect(rect, i);
                label(ui, dim, val, rgb(p.text), false);
                if !picking {
                    ui.interact(dim, row_id.with(("dimension", i)), Sense::hover())
                        .on_hover_text(&config);
                }
            }
            for (i, &c) in columns.iter().enumerate() {
                let col = column_rect(rect, i);
                let intent = row.cells.get(&m.columns[c]).copied();
                let cell = self
                    .grid
                    .get(self.offset + r, c)
                    .filter(|_| intent == Some(CellIntent::Required));
                let status = cell
                    .map(|c| {
                        format!(
                            "{}  {}\n{}",
                            status_text(c),
                            counts(&c.counts),
                            c.reasons.join("\n")
                        )
                    })
                    .unwrap_or_else(|| "Outside the plan".into());
                let detail = format!(
                    "{} · {}\n{} · {}",
                    labels[i],
                    config,
                    intent_label(intent),
                    display_text(&status)
                );
                let id = row_id.with(c);
                if picking {
                    if hit(
                        ui,
                        col,
                        id.with("chat"),
                        &format!("Select cell · {detail}"),
                        None,
                    ) {
                        event = Some(Gesture::Pick(r, Some(c)));
                    }
                    if self.execution {
                        light_cell(ui, col, p, cell);
                    } else {
                        checkbox(ui, col, p, intent);
                    }
                } else if self.execution {
                    if hit(ui, col, id, &detail, None) {
                        event = Some(Gesture::Inspect(r, c));
                    }
                    light_cell(ui, col, p, cell);
                } else {
                    let toggle = self.editable() && intent != Some(CellIntent::NotApplicable);
                    let mut tick = col;
                    let mut inspect = col;
                    if toggle {
                        tick.max.x -= 20.;
                        inspect.min.x = tick.right();
                        let checked = intent == Some(CellIntent::Required);
                        if hit(ui, tick, id, &detail, Some(checked)) {
                            event = Some(Gesture::Edit(vec![r], vec![c], !checked));
                        }
                    }
                    let gap = cell.is_some_and(super::named::gap);
                    if toggle || gap {
                        ui.painter().text(
                            pos2(col.right() - 10., col.center().y),
                            Align2::CENTER_CENTER,
                            if gap { "!" } else { "›" },
                            FontId::proportional(17.),
                            rgb(if gap { p.yellow } else { p.muted }),
                        );
                    }
                    if hit(
                        ui,
                        inspect,
                        id.with("details"),
                        &format!("Inspect {detail}"),
                        None,
                    ) {
                        event = Some(Gesture::Inspect(r, c));
                    }
                    checkbox(ui, tick, p, intent);
                }
            }
        }
        for i in 1..dimensions.len() {
            ui.painter().vline(
                dimension_rect(header, i).left(),
                area.y_range(),
                Stroke::new(1., rgb(p.border)),
            );
        }
        for i in 0..columns.len() {
            ui.painter().vline(
                column_rect(header, i).left(),
                area.y_range(),
                Stroke::new(1., rgb(p.border)),
            );
        }
        ui.painter()
            .rect_stroke(area, 3, Stroke::new(1., rgb(p.border)), StrokeKind::Inside);
        if !self.execution && width < 650. && !self.update.is_empty() {
            ui.weak(self.update);
        }
        event
    }

    fn group(&self, ui: &Ui, rect: Rect, id: egui::Id, text: &str, state: Group) -> bool {
        let header = rect.height() > 40.;
        let p = self.palette;
        let mut area = rect;
        if header {
            area.max.y -= 7.;
            label(ui, area, text, rgb(p.text), true);
            let bar = Rect::from_min_size(
                pos2(rect.left() + 8., rect.bottom() - 5.),
                vec2(rect.width() - 16., 3.),
            );
            ui.painter().rect_filled(bar, 1, rgb(p.border));
            if state.some {
                let end = if state.all {
                    bar.right()
                } else {
                    bar.center().x
                };
                ui.painter().rect_filled(
                    Rect::from_min_max(bar.min, pos2(end, bar.bottom())),
                    1,
                    rgb(p.accent),
                );
            }
        } else if state.some && !state.all {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "–",
                FontId::proportional(18.),
                rgb(p.accent),
            );
        } else {
            checkbox(
                ui,
                area,
                p,
                Some(if state.all {
                    CellIntent::Required
                } else {
                    CellIntent::Off
                }),
            );
        }
        let label = if state.all { "Untick" } else { "Tick" };
        let unit = if header {
            "all matching rows"
        } else {
            "all columns"
        };
        hit(
            ui,
            rect,
            id,
            &format!("{label} {unit} · {text}"),
            Some(state.all),
        )
    }
}

#[derive(Clone, Copy)]
struct Group {
    some: bool,
    all: bool,
}

fn group_state(
    m: &SpecMatrix,
    rows: impl Iterator<Item = usize>,
    columns: impl Iterator<Item = usize> + Clone,
) -> Group {
    let mut some = false;
    let mut all = true;
    for r in rows {
        for c in columns.clone() {
            match m.variants[r].cells.get(&m.columns[c]) {
                Some(CellIntent::NotApplicable) => (),
                Some(CellIntent::Required) => some = true,
                _ => all = false,
            }
            if some && !all {
                return Group { some, all };
            }
        }
    }
    Group {
        some,
        all: all && some,
    }
}
