//! Specification and execution share the authored rows and columns. Only the
//! selected revision supplies the backing plan or evidence.
use super::{draft::Draft, table, *};
use airstrike_sdk::{ProductWindow, SpecGrid, column_label, intent_label};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[derive(Default)]
struct Projection {
    grid: SpecGrid,
    gaps: Vec<(usize, usize)>,
}

pub(super) fn gap(cell: &MatrixCell) -> bool {
    cell.dispositions.contains_key(&Disposition::Missing)
        || cell.dispositions.contains_key(&Disposition::Unspecified)
}

#[derive(Default)]
pub(super) struct Board {
    key: String,
    filter: String,
    page: table::Page,
    offset: usize,
    window: Option<(Option<Uuid>, i32, Arc<ProductWindow>)>,
    // A stable selection follows a variant through changes in table order.
    selected: Option<(Labels, String)>,
    cache: Option<(Option<Uuid>, i32, Arc<Projection>)>,
    draft: Option<Draft>,
    draft_offset: usize,
    update: String,
}

impl Board {
    pub fn choose(&mut self, key: String) {
        if key != self.key {
            self.key = key;
            self.filter.clear();
            self.page = table::Page::default();
            self.offset = 0;
            self.window = None;
            self.selected = None;
            self.cache = None;
            self.update.clear();
        }
    }

    pub fn pending(&self) -> bool {
        self.draft.is_some()
    }

    fn projection(&mut self, plan: Option<&Plan>, run: Option<&Run>) -> Arc<Projection> {
        let Some(plan) = plan else {
            return Arc::default();
        };
        let id = run.map(|r| r.id);
        let revision = run.map_or(plan.revision, |r| r.revision);
        if let Some((prev, rev, grid)) = &self.cache
            && (*prev, *rev) == (id, revision)
        {
            return Arc::clone(grid);
        }
        let grid = match run {
            Some(run) => SpecGrid::execution(run, &self.key),
            None => SpecGrid::preview(plan, &self.key),
        };
        let gaps = grid
            .iter()
            .filter_map(|(at, cell)| gap(cell).then_some(at))
            .collect();
        let projection = Arc::new(Projection { grid, gaps });
        self.cache = Some((id, revision, Arc::clone(&projection)));
        projection
    }

    fn product_window(
        &mut self,
        def: &Definition,
        saved: &SpecMatrix,
        run: Option<Uuid>,
        revision: i32,
    ) -> Result<Arc<ProductWindow>, String> {
        if let Some((id, rev, window)) = &self.window
            && (*id, *rev) == (run, revision)
            && self.offset == window.offset
        {
            return Ok(Arc::clone(window));
        }
        let window = Arc::new(ProductWindow::read(def, saved, self.offset)?);
        self.offset = window.offset;
        self.window = Some((run, revision, Arc::clone(&window)));
        Ok(window)
    }

    fn navigate(&mut self, ui: &mut Ui, window: &ProductWindow, enabled: bool) {
        if window.totals.rows <= window.limit as u64 {
            return;
        }
        let mut row = window.offset + 1;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Rows {}–{} of {}",
                row,
                window.offset + window.table.variants.len(),
                window.totals.rows
            ));
            ui.add_enabled_ui(enabled, |ui| {
                if ui
                    .add_enabled(
                        window.previous().is_some(),
                        egui::Button::new("Previous rows"),
                    )
                    .clicked()
                {
                    row = window.previous().unwrap() + 1;
                }
                if ui
                    .add_enabled(window.next().is_some(), egui::Button::new("Next rows"))
                    .clicked()
                {
                    row = window.next().unwrap() + 1;
                }
                ui.label("Go to row");
                ui.add(
                    egui::DragValue::new(&mut row)
                        .range(1..=window.totals.rows as usize)
                        .update_while_editing(false),
                );
            });
            ui.weak(if enabled {
                "Filter and bulk edits apply to this block."
            } else {
                "Save or discard edits to move between blocks."
            });
        });
        if row != window.offset + 1 {
            self.offset = row - 1;
            self.page = table::Page::default();
            self.selected = None;
            self.update.clear();
            ui.ctx().request_repaint();
        }
    }

    fn edit(
        &mut self,
        current: &TargetDetail,
        table: &SpecMatrix,
        rows: &[usize],
        columns: &[usize],
        required: bool,
    ) -> Result<(), String> {
        if self.draft.is_none() {
            self.draft_offset = self.offset;
        }
        let mut draft = self
            .draft
            .take()
            .unwrap_or_else(|| Draft::begin(&current.target, table));
        if draft.base(current).is_none() || draft.table.key != self.key {
            self.draft = Some(draft);
            return Err(
                "The matrix changed. Discard the old draft and review the new revision.".into(),
            );
        }
        let edit = draft.edit(rows, columns, required);
        let changed = draft.changed(current).unwrap_or(0);
        if changed != 0 {
            self.draft = Some(draft);
        }
        let edit = edit?;
        self.update = format!("{} changed · {} skipped", edit.changed, edit.skipped);
        Ok(())
    }
}

impl Matrix {
    pub(in crate::app) fn pending(&self) -> bool {
        self.board.pending()
    }

    pub(in crate::app) fn describe(
        &self,
        view: &mut ChatView,
        def: &Definition,
        run: Option<&Run>,
    ) {
        if self.rules {
            return;
        }
        let def = if self.frozen {
            let Some(run) = run else { return };
            view.run_id = Some(run.id);
            &run.plan.definition
        } else {
            def
        };
        let board = &self.board;
        let Some(table) = def.matrices.iter().find(|m| m.key == board.key) else {
            return;
        };
        view.kind = "matrix".into();
        view.key.clone_from(&table.key);
        if let Some((config, column)) = &board.selected
            && table.columns.contains(column)
            && let Some((_, row)) = table.saved_row(def, config)
        {
            view.kind = "cell".into();
            view.column.clone_from(column);
            view.config.clone_from(config);
            view.from = row.cells.get(column).copied();
        }
    }
}

fn stats(m: &SpecMatrix) -> (usize, usize) {
    let required = m
        .variants
        .iter()
        .flat_map(|row| row.cells.values())
        .filter(|v| **v == CellIntent::Required)
        .count();
    let undecided = m
        .variants
        .iter()
        .map(|v| m.columns.len().saturating_sub(v.cells.len()))
        .sum();
    (required, undecided)
}

fn title_of(m: &SpecMatrix) -> &str {
    if m.name.trim().is_empty() {
        &m.key
    } else {
        &m.name
    }
}

impl Session {
    pub(super) fn named_matrix(&mut self, ui: &mut Ui, current: &TargetDetail, run: Option<&Run>) {
        let def = run.map_or(&current.definition, |r| &r.plan.definition);
        let plan = run.map(|r| &r.plan).or_else(|| {
            self.work.matrix.plan.as_deref().filter(|p| {
                p.revision == current.target.revision && p.target_id == current.target.id
            })
        });
        let pending = self.work.matrix.board.pending();
        let frozen = run.is_some();
        let mut key = self.work.matrix.board.key.clone();
        if !frozen && let Some(draft) = &self.work.matrix.board.draft {
            key.clone_from(&draft.table.key);
        } else if key.is_empty()
            && let Some(first) = def.matrices.first()
        {
            key.clone_from(&first.key);
        }
        let stale = !frozen
            && self
                .work
                .matrix
                .board
                .draft
                .as_ref()
                .is_some_and(|draft| draft.base(current).is_none());
        ui.horizontal_wrapped(|ui| {
            let selected = def.matrices.iter().find(|m| m.key == key);
            ui.add_enabled_ui(!pending || frozen, |ui| {
                egui::ComboBox::from_id_salt("matrix-picker")
                    .selected_text(selected.map_or("Choose a matrix", title_of))
                    .width(267.)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for m in &def.matrices {
                            ui.selectable_value(&mut key, m.key.clone(), title_of(m))
                                .on_hover_text(format!(
                                    "{}\n{}",
                                    m.description,
                                    super::configuration_count(def, m)
                                ));
                        }
                    });
            });
            if let Some(run) = run {
                ui.weak(format!(
                    "Frozen r{}    ·    Working r{}",
                    run.plan.revision, current.target.revision
                ));
            } else {
                ui.weak(format!("Working r{}", current.target.revision));
                if self.net.busy(Slot::Matrix) {
                    ui.spinner();
                }
            }
        });
        self.work.matrix.board.choose(key);
        let edit_denial = self
            .denial(false)
            .or(stale.then_some("This draft is out of date."));
        let board = &mut self.work.matrix.board;
        let projection = board.projection(plan.filter(|_| !stale), run);
        let grid = &projection.grid;
        let saved = def.matrices.iter().find(|m| m.key == board.key);
        if pending && !frozen {
            board.offset = board.draft_offset;
        }
        let window = if let Some(matrix) = saved.filter(|m| m.product.is_some() && !stale) {
            let revision = run.map_or(current.target.revision, |r| r.plan.revision);
            match board.product_window(def, matrix, run.map(|r| r.id), revision) {
                Ok(window) => {
                    board.navigate(ui, &window, !pending || frozen);
                    Some(window)
                }
                Err(reason) => {
                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                    return;
                }
            }
        } else {
            None
        };
        let offset = window.as_ref().map_or(0, |w| w.offset);
        let source = window.as_ref().map(|w| &w.table).or(saved);
        let m = if frozen {
            source
        } else {
            board.draft.as_ref().map(|d| &d.table).or(source)
        };
        let Some(m) = m else {
            ui.weak("The selected matrix is absent from this revision. Choose another table.");
            return;
        };
        let gaps: Vec<_> = projection
            .gaps
            .iter()
            .copied()
            .filter(|(r, _)| !pending && !frozen && (offset..offset + m.variants.len()).contains(r))
            .map(|(r, c)| (r - offset, c))
            .collect();
        let key = m.key.clone();
        let (rows, ticks, unknown) = if let Some(w) = &window {
            (
                w.totals.rows as usize,
                w.totals.required as usize,
                w.totals.undecided as usize,
            )
        } else {
            let (ticks, unknown) = stats(m);
            (m.variants.len(), ticks, unknown)
        };
        let pending_write = self.net.write_key().is_some();
        let mut save = false;
        let mut discard = false;
        let mut edit_table = false;
        let mut ask = false;
        if pending && !frozen || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            board.page.picking = false;
        }
        ui.horizontal_wrapped(|ui| {
            if !frozen {
                ui.set_min_height(32.);
            }
            if window.is_some() && !frozen && pending {
                ui.weak("Saved");
            }
            ui.strong(quantity(rows, "configuration"));
            ui.weak(quantity(ticks, "requirement"));
            if unknown > 0 {
                ui.weak(format!("{unknown} undecided"));
            }
            if !frozen {
                if let Some(draft) = &board.draft {
                    if let Some(n) = draft.changed(current) {
                        save = call(ui, &format!("Save {}", quantity(n, "change")), edit_denial);
                    } else {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("Draft r{} is out of date.", draft.revision),
                        );
                    }
                    discard = action(
                        ui,
                        "Discard",
                        pending_write.then_some("Wait for the pending request."),
                    );
                } else {
                    let picking = board
                        .page
                        .picking
                        .then_some("Select a row or cell, or press Esc.");
                    edit_table = action(ui, "Edit matrix", edit_denial.or(picking));
                    ask = action(ui, "Ask Coordinator", picking);
                }
            }
            if (!pending || frozen) && !m.variants.is_empty() && !m.columns.is_empty() {
                ui.toggle_value(&mut board.page.picking, "Select for chat")
                    .on_hover_text(
                        "Attach a row or cell to the Coordinator draft without editing any ticks.",
                    );
            }
        });
        if !m.description.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&m.description).weak()).truncate())
                .on_hover_text(&m.description);
        }
        if plan.is_some_and(|p| p.truncated) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Partial plan. Some configurations have no coverage data.",
            );
        }
        if !frozen && plan.is_none() && !self.net.busy(Slot::Matrix) {
            ui.weak(
                "Test case mappings are unavailable. The saved specification is still visible.",
            );
        }
        if m.variants.is_empty() || m.columns.is_empty() {
            ui.weak(if frozen {
                "This run has no configurations or requirement columns for this table."
            } else {
                "Use Edit matrix to choose columns and generate configurations."
            });
        }
        let outcome = table::Table {
            m,
            def,
            grid,
            offset,
            gaps: &gaps,
            palette: self.theme.palette(),
            execution: frozen,
            denial: edit_denial,
            update: &board.update,
            pinned: self.work.chat.pinned().filter(|v| {
                v.page == "matrix"
                    && v.key == key
                    && matches!(v.kind.as_str(), "cell" | "row")
                    && v.target_id == current.target.id
                    && v.revision == current.target.revision
                    && v.run_id == run.map(|r| r.id)
            }),
        }
        .show(ui, &mut board.filter, &mut board.page);
        if let Some(table::Gesture::Pick(r, c)) = outcome {
            board.page.picking = false;
            board.selected = None;
            let row = &m.variants[r];
            let config = row.config.clone();
            let cell = c.map(|c| (m.columns[c].clone(), row.cells.get(&m.columns[c]).copied()));
            let mut view = self.work.chat_view(current);
            if view.kind != "matrix" || view.key != key {
                self.notice = Some("Reopen the matrix and select again.".into());
                return;
            }
            view.config = config;
            if let Some((column, from)) = cell {
                view.kind = "cell".into();
                view.column = column;
                view.from = from;
            } else {
                view.kind = "row".into();
            }
            self.ask_about(view);
            return;
        }
        if let Some(table::Gesture::Inspect(r, c)) = outcome {
            board.selected = Some((m.variants[r].config.clone(), m.columns[c].clone()));
        }
        let inspected = board.selected.as_ref().and_then(|(config, column)| {
            let row = m.variants.iter().position(|v| v.config == *config)?;
            let col = m.columns.iter().position(|v| v == column)?;
            let intent = m.variants[row].cells.get(column).copied();
            let expected = saved
                .filter(|_| !stale)?
                .product
                .as_ref()
                .and_then(|p| p.cell(config, column).1);
            Some((row, col, column_label(def, column), intent, expected))
        });
        if board.selected.is_some() && inspected.is_none() {
            ui.weak("The selected configuration or column is absent from this revision.");
        }
        if let Some(table::Gesture::Edit(rows, cols, required)) = outcome
            && !frozen
            && edit_denial.is_none()
            && let Some(table) = source
            && let Err(reason) = board.edit(current, table, &rows, &cols, required)
        {
            self.error = Some(reason);
        }
        if let Some((r, c, label, intent, expected)) = inspected {
            let mut open = true;
            egui::Window::new(label)
                .id(egui::Id::unique(("cell-detail", current.target.id, &key)))
                .open(&mut open)
                .default_width(475.)
                .max_width(ui.ctx().content_rect().width() - 60.)
                .max_height(ui.ctx().content_rect().height() * 0.7)
                .vscroll(true)
                .show(ui.ctx(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(intent_label(intent));
                        if action(
                            ui,
                            "Ask about cell",
                            (pending && !frozen).then_some("Save or discard pending ticks first."),
                        ) {
                            self.ask_about(self.work.chat_view(current));
                            ui.close();
                        }
                        if gaps.len() > 1
                            && let Ok(index) = gaps.binary_search(&(r, c))
                        {
                            ui.weak(format!("Gap {} of {}", index + 1, gaps.len()));
                            if ui.button("Next gap").clicked()
                                && let Some(table) = source
                            {
                                let (row, col) = gaps[(index + 1) % gaps.len()];
                                self.work.matrix.board.selected = Some((
                                    table.variants[row].config.clone(),
                                    table.columns[col].clone(),
                                ));
                            }
                        }
                    });
                    if let Some(expected) = expected {
                        ui.strong("Expected behavior");
                        ui.label(&expected.text);
                        if !expected.behaviors.is_empty() {
                            ui.weak(format!("Checks · {}", expected.behaviors.join(", ")));
                        }
                    }
                    if let Some(cell) = grid
                        .get(offset + r, c)
                        .filter(|_| intent == Some(CellIntent::Required))
                    {
                        self.cell(ui, current, cell, run);
                    } else if let Some((config, column)) = &self.work.matrix.board.selected {
                        ui.label(format!(
                            "{}   ·   {}",
                            crate::inputs::column_reference(column),
                            super::super::plan::configuration(config)
                        ));
                        if intent == Some(CellIntent::Required) {
                            ui.weak(if pending && !frozen {
                                "Save the specification to preview updated test case mappings."
                            } else {
                                "No mapping in the displayed plan."
                            });
                        }
                    }
                });
            if !open {
                self.work.matrix.board.selected = None;
            }
        }
        if discard {
            self.work.matrix.board.draft = None;
            self.work.matrix.board.update.clear();
        } else if save {
            self.save_matrix(current);
        } else if edit_table && let Some(editor) = Editor::existing(current, Kind::Matrix, &key) {
            self.edit(editor);
        } else if ask {
            self.ask_about(self.work.chat_view(current));
        }
    }

    fn save_matrix(&mut self, current: &TargetDetail) {
        if self.denial(false).is_some() {
            return;
        }
        let Some(body) = self
            .work
            .matrix
            .board
            .draft
            .as_ref()
            .and_then(|d| d.save(current))
        else {
            return;
        };
        let target = current.target.id;
        self.net.submit(
            move |api| async move { api.save_definition(target, &body).await },
            |app, detail| {
                app.work.matrix.board.draft = None;
                app.work.matrix.board.update.clear();
                app.notice = Some(format!("Saved matrix revision {}.", detail.target.revision));
                app.set_detail(detail);
                app.refresh();
            },
        );
    }
}
