use super::{widgets::*, *};
use airstrike_sdk::{Light, MatrixCell, matrix_cells, preview_cells};
use std::collections::{BTreeMap, BTreeSet};

mod draft;
mod named;
mod table;

const PAGE_ROWS: usize = 40;
const PAGE_COLUMNS: usize = 12;

#[derive(Default)]
pub(super) struct Matrix {
    pub frozen: bool,
    rules: bool,
    transpose: bool,
    filter: String,
    page: usize,
    columns: usize,
    selection: Option<(Labels, String)>,
    plan: Option<Arc<Plan>>,
    working: Arc<Vec<MatrixCell>>,
    recorded: Option<(Uuid, i32, Arc<Vec<MatrixCell>>)>,
    board: named::Board,
}

impl Matrix {
    pub(super) fn is_working(&self) -> bool {
        !self.frozen && !self.rules
    }

    pub(super) fn select_table(&mut self, key: String) {
        self.frozen = false;
        self.rules = false;
        self.board.choose(key);
    }
}

fn configuration_count(def: &Definition, m: &SpecMatrix) -> String {
    m.totals(def)
        .map_or_else(|err| err, |t| quantity(t.rows as usize, "configuration"))
}

fn exact_configuration(config: &Labels) -> Filters {
    config
        .iter()
        .map(|(k, v)| (k.clone(), vec![v.clone()]))
        .collect()
}

fn status_text(cell: &MatrixCell) -> std::borrow::Cow<'static, str> {
    if cell.provisional {
        format!("{} · Provisional", cell.status_label()).into()
    } else {
        cell.status_label().into()
    }
}

fn draft_case(current: &TargetDetail, config: &Labels, behavior: &Behavior) -> Editor {
    let mut editor = Editor::create(current, Kind::Case);
    let case = editor.draft.cases.last_mut().unwrap();
    case.name.clone_from(&behavior.name);
    case.when = exact_configuration(config);
    let step = &mut case.steps[0];
    step.action.clone_from(&behavior.action);
    step.behaviors.push(behavior.key.clone());
    // Require a real task choice before saving a case for an uncovered rule.
    step.task = Task::Command {
        command: String::new(),
    };
    editor
}

struct Pivot<'a> {
    rows: Vec<String>,
    columns: Vec<String>,
    cells: BTreeMap<(String, String), &'a MatrixCell>,
}

impl<'a> Pivot<'a> {
    fn new(cells: &'a [MatrixCell], filter: &str, transpose: bool) -> Self {
        let mut rows = BTreeSet::new();
        let mut columns = BTreeSet::new();
        let mut map = BTreeMap::new();
        let query = filter.trim().to_lowercase();
        for cell in cells {
            // Keep values containing the display separator from merging
            // otherwise distinct sets of dimension labels.
            let mut row = if cell.config.is_empty() {
                cell.row_label()
            } else {
                cell.config
                    .iter()
                    .map(|(key, value)| {
                        let value = value.replace('\\', "\\\\").replace('·', "\\·");
                        format!("{key}={value}")
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            let mut col = cell.action.clone();
            if !query.is_empty()
                && !format!(
                    "{row} {col} {} {} {}",
                    status_text(cell),
                    cell.behaviors.join(" "),
                    cell.cases.join(" ")
                )
                .to_lowercase()
                .contains(&query)
            {
                continue;
            }
            if transpose {
                std::mem::swap(&mut row, &mut col);
            }
            rows.insert(row.clone());
            columns.insert(col.clone());
            map.insert((row, col), cell);
        }
        Self {
            rows: rows.into_iter().collect(),
            columns: columns.into_iter().collect(),
            cells: map,
        }
    }
}

impl Session {
    pub(super) fn working_matrix(&mut self) {
        self.navigate(Page::Matrix);
        self.work.matrix.frozen = false;
        self.work.matrix.rules = false;
        let Some(target) = self.selected else { return };
        self.net.read(
            Slot::Matrix,
            move |api| async move {
                let plan = api.preview(target, &LaunchScope::default()).await?;
                let cells = if plan.definition.matrices.is_empty() {
                    preview_cells(&plan)
                } else {
                    vec![]
                };
                Ok((plan, cells))
            },
            |app, (plan, cells)| {
                if app.selected == Some(plan.target_id) {
                    app.work.matrix.plan = Some(Arc::new(plan));
                    app.work.matrix.working = Arc::new(cells);
                }
            },
        );
    }

    pub(super) fn frozen_matrix(&mut self) {
        self.navigate(Page::Matrix);
        self.work.matrix.frozen = true;
        self.work.matrix.rules = false;
        self.ensure_run();
    }

    pub(super) fn matrix(&mut self, ui: &mut Ui, current: &TargetDetail) {
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Matrix.title());
            if ui
                .selectable_label(self.work.matrix.is_working(), "Specification")
                .clicked()
            {
                self.working_matrix();
            }
            if ui
                .selectable_label(
                    self.work.matrix.frozen && !self.work.matrix.rules,
                    "Execution",
                )
                .clicked()
            {
                self.frozen_matrix();
            }
            if ui
                .add_enabled(
                    !self.work.matrix.board.pending(),
                    Button::selectable(self.work.matrix.rules, "Edit rules"),
                )
                .on_disabled_hover_text("Save or discard pending ticks in Specification first.")
                .clicked()
            {
                self.work.matrix.rules = true;
            }
            if self.work.matrix.is_working() && !self.work.matrix.board.pending() {
                self.add_button(ui, current, Kind::Matrix);
            }
        });
        ui.separator();
        if self.work.matrix.rules {
            self.rules(ui, current);
            return;
        }
        let run = if self.work.matrix.frozen {
            self.run_picker(ui);
            ui.horizontal_wrapped(|ui| {
                for signal in [
                    Light::Green,
                    Light::Yellow,
                    Light::Red,
                    Light::White,
                    Light::Blue,
                    Light::Dash,
                ] {
                    light(ui, self.theme, signal, signal.label());
                }
            });
            let Some(run) = self.work.execution.run.clone() else {
                return;
            };
            Some(run)
        } else {
            None
        };
        let definition = run
            .as_ref()
            .map_or(&current.definition, |r| &r.plan.definition);
        if !definition.matrices.is_empty() || (run.is_none() && self.work.matrix.board.pending()) {
            self.named_matrix(ui, current, run.as_deref());
            return;
        }
        let cells = if let Some(run) = &run {
            let saved = &mut self.work.matrix.recorded;
            if saved
                .as_ref()
                .is_none_or(|(id, rev, _)| *id != run.id || *rev != run.revision)
            {
                *saved = Some((run.id, run.revision, Arc::new(matrix_cells(run))));
            }
            let c = &run.assessment.coverage;
            ui.label(format!("Frozen revision {}    •    {} applicable    •    {} selected    •    {} evaluated    •    {}",
                run.plan.revision,c.applicable,c.selected,c.evaluated,quantity(c.gaps as usize, "gap")));
            if c.truncated {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Truncated plan. Totals cover the frozen selection.",
                );
            }
            saved.as_ref().unwrap().2.clone()
        } else {
            if self.net.busy(Slot::Matrix) {
                ui.spinner();
            }
            if self
                .work
                .matrix
                .plan
                .as_ref()
                .is_none_or(|p| p.revision != current.target.revision)
            {
                ui.weak("Preview this working revision to inspect coverage.");
                if !self.net.busy(Slot::Matrix) && ui.button("Preview matrix").clicked() {
                    self.working_matrix();
                }
                return;
            }
            ui.weak(format!(
                "Revision {}   •   Working coverage. Open Execution to inspect results.",
                current.target.revision
            ));
            if self
                .work
                .matrix
                .plan
                .as_ref()
                .is_some_and(|plan| plan.truncated)
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "This preview is truncated. Narrow the launch scope for complete coverage.",
                );
            }
            self.work.matrix.working.clone()
        };
        let state = &mut self.work.matrix;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut state.filter)
                        .desired_width(272.)
                        .hint_text("Filter operation, configuration or status"),
                )
                .changed()
            {
                state.page = 0;
                state.columns = 0;
            }
            if ui.checkbox(&mut state.transpose, "Transpose").changed() {
                state.page = 0;
                state.columns = 0;
            }
        });
        let grid = Pivot::new(&cells, &state.filter, state.transpose);
        let pages = grid.rows.len().div_ceil(PAGE_ROWS);
        state.page = state.page.min(pages.saturating_sub(1));
        let column_pages = grid.columns.len().div_ceil(PAGE_COLUMNS);
        state.columns = state.columns.min(column_pages.saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "{} of {}   •   {}",
                grid.cells.len(),
                quantity(cells.len(), "grouped cell"),
                quantity(grid.rows.len(), "row")
            ));
            if pages > 1 {
                if action(ui, "Previous", (state.page == 0).then_some("First page.")) {
                    state.page -= 1;
                }
                ui.label(format!("{} of {pages}", state.page + 1));
                if action(
                    ui,
                    "Next",
                    (state.page + 1 >= pages).then_some("Last page."),
                ) {
                    state.page += 1;
                }
            }
            if column_pages > 1 {
                if action(
                    ui,
                    "Previous columns",
                    (state.columns == 0).then_some("First columns."),
                ) {
                    state.columns -= 1;
                }
                ui.label(format!("{} of {column_pages}", state.columns + 1));
                if action(
                    ui,
                    "Next columns",
                    (state.columns + 1 == column_pages).then_some("Last columns."),
                ) {
                    state.columns += 1;
                }
            }
        });
        if grid.rows.is_empty() {
            ui.weak("No matching cells. Review the rules and test case mappings.");
            return;
        }
        let cols = grid
            .columns
            .iter()
            .skip(state.columns * PAGE_COLUMNS)
            .take(PAGE_COLUMNS);
        ScrollArea::horizontal().id_salt("cells").show(ui, |ui| {
            egui::Grid::new(("grid", state.transpose, state.page, state.columns))
                .striped(true)
                .spacing([16., 8.])
                .show(ui, |ui| {
                    ui.strong(if state.transpose {
                        "Operation"
                    } else {
                        "Configuration"
                    });
                    for col in cols.clone() {
                        ui.strong(col);
                    }
                    ui.end_row();
                    for row in grid
                        .rows
                        .iter()
                        .skip(PAGE_ROWS * state.page)
                        .take(PAGE_ROWS)
                    {
                        ui.strong(row);
                        for col in cols.clone() {
                            if let Some(&cell) = grid.cells.get(&(row.clone(), col.clone())) {
                                let key = (cell.config.clone(), cell.action.clone());
                                let chosen = state.selection.as_ref() == Some(&key);
                                let result = cell_button(ui, self.theme, cell, chosen);
                                if result {
                                    state.selection = Some(key);
                                }
                            } else {
                                ui.weak("–").on_hover_text("No matching obligation");
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        if let Some((config, action)) = &state.selection
            && let Some(cell) = grid
                .cells
                .values()
                .find(|c| &c.config == config && &c.action == action)
        {
            self.cell(ui, current, cell, run.as_deref());
        }
    }

    fn cell(&mut self, ui: &mut Ui, current: &TargetDetail, cell: &MatrixCell, run: Option<&Run>) {
        section(ui, format!("{}   /   {}", cell.action, cell.row_label()));
        let definition = run.map_or(&current.definition, |r| &r.plan.definition);
        ui.horizontal_wrapped(|ui| {
            light(ui, self.theme, cell.light, &status_text(cell));
            count_label(ui, &cell.counts);
            if definition.matrices.is_empty() && ui.button("Ask Coordinator").clicked() {
                self.ask_coordinator(Some(format!(
                    "Operation {} at {} • {}",
                    cell.action,
                    cell.row_label(),
                    run.map_or_else(
                        || format!("working revision {}", current.target.revision),
                        |r| format!("run {}", r.id)
                    )
                )));
            }
            if run.is_none() && !self.work.matrix.board.pending() {
                self.edit_button(ui, current, Kind::Action, &cell.action);
                if action(ui, "+ Expected behavior for this cell", self.denial(false)) {
                    let mut editor = Editor::create(current, Kind::Behavior);
                    let b = editor.draft.behaviors.last_mut().unwrap();
                    b.action.clone_from(&cell.action);
                    b.when = exact_configuration(&cell.config);
                    self.edit(editor);
                }
            }
        });
        for reason in &cell.reasons {
            ui.weak(display_text(reason));
        }
        let missing: BTreeSet<_> = self
            .work
            .matrix
            .plan
            .iter()
            .filter(|_| run.is_none() && cell.dispositions.contains_key(&Disposition::Missing))
            .flat_map(|p| &p.obligations)
            .filter(|o| {
                o.disposition == Disposition::Missing
                    && o.action == cell.action
                    && o.config == cell.config
            })
            .map(|o| o.behavior.clone())
            .collect();
        for behavior in definition
            .behaviors
            .iter()
            .filter(|b| cell.behaviors.contains(&b.key))
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{}    •    {}    •    {} {} {}",
                    behavior.name,
                    behavior.expectation,
                    behavior.check.field,
                    behavior.check.comparison,
                    behavior.check.value
                ));
                if run.is_none() && !self.work.matrix.board.pending() {
                    self.edit_button(ui, current, Kind::Behavior, &behavior.key);
                    if missing.contains(&behavior.key) {
                        if action(ui, "+ Test case", self.denial(false)) {
                            self.edit(draft_case(current, &cell.config, behavior));
                        }
                        if let Some(author) = definition.agents.iter()
                            .find(|a| a.role == AgentRole::CaseAuthor && !a.disabled)
                            && ui.button("Ask Case Author").clicked()
                        {
                            self.conversation(Some(&author.key), Some(format!(
                                "Missing test case for expected behavior {} on operation {} in {} at revision {}",
                                behavior.key, behavior.action, cell.row_label(), current.target.revision
                            )));
                        }
                    }
                }
            });
        }
        for key in &cell.cases {
            let working = current.definition.cases.iter().find(|c| &c.key == key);
            let mut caption = format!("Test case   {key}");
            if let Some(run) = run
                && let Some(frozen) = definition.cases.iter().find(|c| &c.key == key)
                && working != Some(frozen)
            {
                ui.collapsing(
                    format!("Frozen test case   {key}   ·   r{}", run.plan.revision),
                    |ui| {
                        ui.strong(&frozen.name);
                        for (index, step) in frozen.steps.iter().enumerate() {
                            ui.label(format!(
                                "{}. {}   ·   {}",
                                index + 1,
                                step.name,
                                step.action
                            ));
                        }
                        ui.collapsing("Definition JSON", |ui| json(ui, frozen));
                    },
                );
                caption = format!(
                    "Working test case   {key}   ·   r{}",
                    current.target.revision
                );
            } else if working.is_none() {
                ui.label(format!("Test case   {key}   ·   definition unavailable"));
            }
            if working.is_some() && ui.link(caption).clicked() {
                self.open_case(key);
            }
        }
        if let Some(run) = run {
            for job in run.jobs.iter().filter(|j| cell.jobs.contains(&j.id)) {
                if ui
                    .link(format!(
                        "Job {}    {}    {}",
                        short(job.id),
                        job.host,
                        job.status
                    ))
                    .clicked()
                {
                    self.open_run(run.id, Some(job.id));
                }
                for result in run.assessment.checks.iter().filter(|c| {
                    c.assignment_key == job.assignment_key && cell.checks.contains(&c.key)
                }) {
                    self.check(ui, run, job, result);
                }
            }
        }
    }

    fn rules(&mut self, ui: &mut Ui, current: &TargetDetail) {
        let d = &current.definition;
        ui.weak("Rules apply to future plans. Existing runs retain the expectations they used.");
        ui.horizontal_wrapped(|ui| {
            for kind in [
                Kind::Matrix,
                Kind::Action,
                Kind::Behavior,
                Kind::Dimension,
                Kind::Exclusion,
            ] {
                self.add_button(ui, current, kind);
            }
        });
        if !d.matrices.is_empty() {
            section(ui, "Spec Matrices");
            for m in &d.matrices {
                ui.horizontal_wrapped(|ui| {
                    if ui.link(&m.name).clicked() {
                        self.work.matrix.select_table(m.key.clone());
                        self.working_matrix();
                    }
                    ui.monospace(&m.key);
                    self.entry_origin(ui, m.origin, Kind::Matrix, &m.key, true);
                    self.edit_button(ui, current, Kind::Matrix, &m.key);
                    self.duplicate_button(ui, current, Kind::Matrix, &m.key);
                    ui.weak(configuration_count(d, m));
                });
                if !m.description.is_empty() {
                    ui.weak(&m.description);
                }
            }
        }
        section(ui, "Operations and expected behaviors");
        for a in &d.actions {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&a.name);
                ui.monospace(&a.key);
                self.entry_origin(ui, a.origin, Kind::Action, &a.key, true);
                self.edit_button(ui, current, Kind::Action, &a.key);
            });
            if !a.precondition.is_empty() {
                ui.label(&a.precondition);
            }
            for b in d.behaviors.iter().filter(|b| b.action == a.key) {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(16.);
                    ui.label(&b.name);
                    ui.monospace(&b.key);
                    self.entry_origin(ui, b.origin, Kind::Behavior, &b.key, true);
                    ui.weak(b.expectation.to_string());
                    self.edit_button(ui, current, Kind::Behavior, &b.key);
                    self.duplicate_button(ui, current, Kind::Behavior, &b.key);
                });
                ui.collapsing(
                    format!("{}   /   Assertion and applicability", b.key),
                    |ui| json(ui, b),
                );
            }
            ui.separator();
        }
        section(ui, "Parameters and exceptions");
        for dimension in &d.dimensions {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&dimension.name);
                ui.monospace(&dimension.key);
                self.entry_origin(ui, dimension.origin, Kind::Dimension, &dimension.key, true);
                ui.label(dimension.values.join(", "));
                self.edit_button(ui, current, Kind::Dimension, &dimension.key);
            });
        }
        for exclusion in &d.exclusions {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&exclusion.key);
                ui.label(&exclusion.reason);
                self.edit_button(ui, current, Kind::Exclusion, &exclusion.key);
            });
        }
    }
}

fn cell_button(ui: &mut Ui, theme: Theme, cell: &MatrixCell, chosen: bool) -> bool {
    let status = status_text(cell);
    let label = format!("{} {status}", cell.light.symbol());
    let detail = format!(
        "{}   /   {}\n{}\n{}\n{}",
        cell.action,
        cell.row_label(),
        status,
        counts(&cell.counts),
        cell.reasons.join("\n")
    );
    let mut clicked = false;
    ui.horizontal(|ui| {
        let p = theme.palette();
        let fill = rgb(cell.light.color(p));
        if cell.light != Light::Dash {
            let (area, hit) = ui.allocate_exact_size(egui::vec2(14., 26.), egui::Sense::click());
            let hit = hit
                .on_hover_text(&detail)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &detail));
            clicked |= hit.clicked();
            if hit.has_focus() {
                hit.show_tooltip_text(&detail);
            }
            ui.painter().circle_filled(area.center(), 5., fill);
            if cell.light == Light::White {
                ui.painter()
                    .circle_stroke(area.center(), 5., egui::Stroke::new(1., rgb(p.muted)));
            }
        }
        let response = ui.selectable_label(chosen, label).on_hover_text(&detail);
        if response.has_focus() {
            response.show_tooltip_text(&detail);
        }
        clicked |= response.clicked();
        if cell.light == Light::Red && cell.active {
            ui.colored_label(rgb(p.blue), "▶");
        }
        let n = cell.obligations.len();
        if n > 1 {
            ui.weak(counts(&cell.counts));
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisional_verdicts_keep_their_light_and_can_be_filtered() {
        let inputs = [
            MatrixCell {
                action: "save".into(),
                light: Light::Green,
                provisional: true,
                ..Default::default()
            },
            MatrixCell {
                action: "load".into(),
                light: Light::Green,
                ..Default::default()
            },
        ];
        let grid = Pivot::new(&inputs, "provisional", false);
        assert_eq!(grid.columns, ["save"]);
        assert_eq!(status_text(&inputs[0]), "Pass · Provisional");
        assert_eq!(status_text(&inputs[1]), "Pass");
    }

    #[test]
    fn a_missing_case_draft_pins_the_behavior_and_configuration_without_executing_anything() {
        let current = TargetDetail::default();
        let config = Labels::from([("role".into(), "viewer".into())]);
        let behavior = Behavior {
            action: "edit".into(),
            key: "denied".into(),
            name: "Read-only document".into(),
            ..Default::default()
        };
        let editor = draft_case(&current, &config, &behavior);
        let case = editor.draft.cases.last().unwrap();
        assert!(current.definition.cases.is_empty());
        assert_eq!(case.when["role"], ["viewer"]);
        assert_eq!(case.steps[0].action, "edit");
        assert_eq!(case.steps[0].behaviors, ["denied"]);
        assert!(matches!(&case.steps[0].task, Task::Command {command} if command.is_empty()));
    }

    #[test]
    fn incoming_revisions_refresh_only_the_working_grid() {
        let mut matrix = Matrix::default();
        assert!(matrix.is_working());
        matrix.frozen = true;
        assert!(!matrix.is_working());
        matrix.rules = true;
        assert!(!matrix.is_working());
        matrix.frozen = false;
        assert!(!matrix.is_working());
    }

    #[test]
    fn the_status_light_itself_opens_the_matrix_cell() {
        let ctx = Context::default();
        let cell = MatrixCell {
            light: Light::Red,
            action: "save".into(),
            ..Default::default()
        };
        let mut initial = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!cell_button(ui, Theme::MaterialLight, &cell, false));
        });
        let point = initial
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Circle(c) => Some(c.center),
                _ => None,
            })
            .expect("status circle");
        initial.textures_delta.clear();
        let mut opened = false;
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    opened |= cell_button(ui, Theme::MaterialLight, &cell, false);
                },
            )
            .textures_delta
            .clear();
        }
        assert!(opened);
    }

    #[test]
    fn transpose_and_filter_preserve_cell_identity() {
        let first = MatrixCell {
            action: "save".into(),
            config: Labels::from([("role".into(), "editor".into())]),
            ..Default::default()
        };
        let second = MatrixCell {
            action: "reopen".into(),
            ..first.clone()
        };
        let inputs = [first, second];
        let normal = Pivot::new(&inputs, "", false);
        assert_eq!(normal.rows, ["role=editor"]);
        assert_eq!(normal.columns, ["reopen", "save"]);
        let rotated = Pivot::new(&inputs, "SAVE", true);
        assert_eq!(rotated.rows, ["save"]);
        assert_eq!(rotated.cells.values().copied().next(), Some(&inputs[0]));
    }
}
