//! Named tables edit scope from the Target definition. A run always uses its
//! own snapshot, even when the matrix has since been renamed or retired.
use super::*;
use crate::sheet::{Mark, Table, TableRow};
use crate::state::MatrixDraft;
use airstrike_sdk::{ProductWindow, SpecGrid, column_label, intent_label, intent_symbol};

fn totals(totals: &MatrixTotals) -> String {
    format!(
        "{} · {} required · {} undecided",
        quantity(totals.rows as usize, "configuration"),
        totals.required,
        totals.undecided
    )
}

fn intent_mark(intent: Option<CellIntent>) -> Mark {
    let tone = match intent {
        Some(CellIntent::Required) => Tone::Accent,
        Some(CellIntent::Off) => Tone::Normal,
        Some(CellIntent::NotApplicable) => Tone::Muted,
        None => Tone::Warn,
    };
    Mark::new(intent_symbol(intent), tone)
}

fn result_mark(cell: Option<&MatrixCell>) -> Mark {
    let light = cell.map_or(Light::Dash, |cell| cell.light);
    Mark {
        symbol: light.symbol(),
        tone: light.into(),
        active_failure: light == Light::Red && cell.is_some_and(|cell| cell.active),
    }
}

impl Context<'_> {
    fn matrix_context(&self, source: Matrix) -> String {
        let revision = self
            .store
            .plan(source)
            .map_or(self.detail.target.revision, |p| p.revision);
        match source {
            Matrix::Working => format!("working r{revision}"),
            Matrix::Preview => format!("preview r{revision}"),
            Matrix::Frozen(run) => format!("run {run} at r{revision}"),
        }
    }

    fn design_tools(&self, matrix: &SpecMatrix) -> impl Iterator<Item = Button> {
        let key = matrix.key.as_str();
        [
            self.operator(Button::new(
                'e',
                "Edit matrix",
                Cmd::Design(MatrixDraft::Edit(key.into())),
            )),
            self.operator(Button::new(
                'G',
                "Generate configurations",
                Cmd::Design(MatrixDraft::Generate(key.into())),
            )),
        ]
        .into_iter()
        .take(if matrix.product.is_some() { 1 } else { 2 })
    }

    pub(super) fn spec_definition(&self, source: Matrix) -> Option<&Definition> {
        match source {
            Matrix::Working => Some(&self.detail.definition),
            _ => self.store.plan(source).map(|plan| &plan.definition),
        }
    }

    pub(super) fn spec_list(&self, mut page: Sheet, source: Matrix, def: &Definition) -> Sheet {
        page.subtitle = if source == Matrix::Working {
            "Open a table to choose the requirements. Test cases implement them.".into()
        } else {
            "Open a table to inspect assertions, test cases and jobs.".into()
        };
        page.legend.clear();
        let context = self.matrix_context(source);
        for matrix in &def.matrices {
            let columns = matrix
                .columns
                .iter()
                .map(|c| column_label(def, c))
                .collect::<Vec<_>>();
            let mut row = Row::new(
                &matrix.key,
                optional(&matrix.name, &matrix.key),
                inventory::provenance(
                    matrix.origin,
                    matrix.totals(def).map_or_else(|err| err, |t| totals(&t)),
                ),
            )
            .detail(format!(
                "{}\n\nParameters\n{}\n\nColumns\n{}\n\nKey  {}",
                matrix.description,
                join(&matrix.dimensions, "Base configuration"),
                join(&columns, "No columns yet"),
                matrix.key
            ))
            .open(
                "Open table",
                Cmd::Go(Page::Spec(source, matrix.key.clone())),
            );
            if source == Matrix::Working {
                row.actions.extend(self.design_tools(matrix));
                row = row.button(self.operator(Button::new(
                    'D',
                    "Retire matrix",
                    Cmd::RetireMatrix(matrix.key.clone()),
                )));
                if matrix.origin == Some(Origin::Inferred) {
                    row = row.button(self.owner(self.coordinator_draft(
                        'U',
                        "Draft approval",
                        format!(
                            "/approve matrix {} @{}",
                            matrix.key, self.detail.target.revision
                        ),
                    )));
                }
            }
            row = row.button(self.coordinator_draft(
                'C',
                "Ask Coordinator",
                format!("Review Spec Matrix {} in {context}. ", matrix.key),
            ));
            page.push(row);
        }
        page
    }

    fn spec_grid(&self, source: Matrix, key: &str) -> SpecGrid {
        match source {
            Matrix::Frozen(id) => self.store.run(id).map(|r| SpecGrid::execution(r, key)),
            _ => self.store.plan(source).map(|p| SpecGrid::preview(p, key)),
        }
        .unwrap_or_default()
    }

    pub fn spec(&self, source: Matrix, key: &str, selected: Option<&str>, offset: usize) -> Sheet {
        let plan = self.store.plan(source);
        let frozen = matches!(source, Matrix::Frozen(_));
        let mut page = Sheet::new("Spec Matrix", "", "Waiting for the selected revision…");
        page.action('g', "All matrices", Cmd::Go(Page::Matrix(source)));
        if source == Matrix::Working {
            if let Some(run) = self.store.history.rows.first() {
                page.action(
                    'M',
                    "Execution",
                    Cmd::Go(Page::Spec(Matrix::Frozen(run.id), key.into())),
                );
            }
            inventory::rule_actions(&mut page);
        } else {
            page.action(
                'w',
                "Specification",
                Cmd::Go(Page::Spec(Matrix::Working, key.into())),
            );
            if let Matrix::Frozen(id) = source {
                page.action('J', "Jobs", Cmd::Go(Page::Run(id)));
            }
        }
        let Some(def) = self.spec_definition(source) else {
            return page;
        };
        let Some(matrix) = def.matrices.iter().find(|m| m.key == key) else {
            page.empty =
                format!("Matrix {key} is absent from this revision. Press g to list its matrices.");
            return page;
        };
        let window = if matrix.product.is_some() {
            match ProductWindow::read(def, matrix, offset) {
                Ok(w) => Some(w),
                Err(reason) => {
                    page.empty = reason;
                    return page;
                }
            }
        } else {
            None
        };
        if source == Matrix::Working {
            page.actions.splice(1..1, self.design_tools(matrix));
        }
        if source == Matrix::Working && window.is_none() {
            page.actions.push(self.operator(Button::new(
                'a',
                "Add configuration",
                Cmd::Design(MatrixDraft::OneVariant(key.into())),
            )));
        }
        let context = self.matrix_context(source);
        let working = self.detail.target.revision;
        let revision = plan.map_or(working, |p| p.revision);
        let mode = match source {
            Matrix::Working => format!("Specification r{working}"),
            Matrix::Preview => format!("Preview r{revision}"),
            Matrix::Frozen(id) => format!("Execution {} · r{revision}", short(id)),
        };
        let different = if revision == working {
            String::new()
        } else {
            format!(" · working r{working}")
        };
        page.title = format!("{} · {mode}{different}", optional(&matrix.name, key));
        page.subtitle = format!(
            "{}{} · ← → column",
            if plan.is_some_and(|p| p.truncated) {
                "Partial plan · "
            } else {
                ""
            },
            window.as_ref().map_or_else(
                || matrix.totals(def).map_or_else(|err| err, |t| totals(&t)),
                |w| totals(&w.totals)
            )
        );
        if let Some(w) = &window
            && w.totals.rows > w.limit as u64
        {
            if let Some(offset) = w.previous() {
                page.action('[', "Previous rows", Cmd::MatrixOffset(offset));
            }
            if let Some(offset) = w.next() {
                page.action(']', "Next rows", Cmd::MatrixOffset(offset));
            }
            page.subtitle = format!(
                "Rows {}–{} · [ ] blocks · filter this block · {}",
                w.offset + 1,
                w.offset + w.table.variants.len(),
                page.subtitle
            );
        }
        let offset = window.as_ref().map_or(0, |w| w.offset);
        let variants = &window.as_ref().map_or(matrix, |w| &w.table).variants;
        if matrix.columns.is_empty() || variants.is_empty() {
            page.empty = if window.is_some() {
                "No supported configurations or columns. Review the matrix definition."
            } else if source == Matrix::Working {
                "No cells yet. Press e for columns, a for one configuration or G to generate combinations."
            } else {
                "No cells yet in this revision."
            }
            .into();
            return page;
        }
        if frozen {
            legend(&mut page);
        } else {
            page.legend = vec![
                (Tone::Accent, "☑ Required  "),
                (Tone::Normal, "☐ Unticked  "),
                (Tone::Warn, "? Undecided  "),
                (Tone::Muted, "— Inapplicable"),
            ];
        }
        let dimensions = matrix
            .dimensions
            .iter()
            .map(|k| {
                def.dimensions
                    .iter()
                    .find(|d| &d.key == k)
                    .map_or(k.as_str(), |d| optional(&d.name, k))
                    .to_owned()
            })
            .collect();
        let columns = matrix
            .columns
            .iter()
            .map(|k| (k.clone(), column_label(def, k)))
            .collect();
        let default = if frozen {
            result_mark(None)
        } else {
            intent_mark(None)
        };
        let mut table = Table::new(dimensions, columns, selected, default);
        let indexes: HashMap<_, _> = matrix
            .columns
            .iter()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let cells = self.spec_grid(source, key);
        for (i, variant) in variants.iter().enumerate() {
            let id = crate::state::matrix_row_id(&variant.config);
            let title = labels(&variant.config);
            let marks = variant
                .cells
                .iter()
                .filter_map(|(k, &intent)| {
                    let &j = indexes.get(k)?;
                    let mark = if frozen {
                        result_mark(cells.get(offset + i, j))
                    } else {
                        intent_mark(Some(intent))
                    };
                    Some((j, mark))
                })
                .collect();
            let dimensions = matrix
                .dimensions
                .iter()
                .map(|k| variant.config.get(k).cloned().unwrap_or_default())
                .collect();
            table
                .rows
                .insert(id.clone(), TableRow { dimensions, marks });
            let Some(j) = table.selected else {
                page.push(Row::new(
                    id,
                    title,
                    "Column absent from this revision. Press ← or → to select one.",
                ));
                continue;
            };
            let (column, label) = &table.columns[j];
            let intent = variant.cells.get(column).copied();
            let cell = cells.get(offset + i, j);
            let marker = if frozen {
                result_mark(cell)
            } else {
                intent_mark(intent)
            };
            let status = if intent != Some(CellIntent::Required) {
                intent_label(intent).to_owned()
            } else if let Some(cell) = cell {
                let label = run::judgment(cell.status_label(), cell.provisional);
                if frozen && cell.light != Light::Dash {
                    format!("{label} · {}", counts(&cell.counts))
                } else {
                    label
                }
            } else if frozen {
                "Outside run selection".into()
            } else {
                "Required".into()
            };
            let prompt = format!(
                "Review Spec Matrix {key} in {context}. Configuration {title}. Requirement {column}. Status {status}. "
            );
            let mut row = Row::new(&id, title, format!("{} {label} · {status}", marker.symbol));
            row.tone = marker.tone;
            if source == Matrix::Working {
                let toggle = if intent == Some(CellIntent::Required) {
                    "Untick"
                } else {
                    "Tick"
                };
                row = row
                    .button(self.operator(Button::new('x', toggle, Cmd::Tick)).require(
                        intent != Some(CellIntent::NotApplicable),
                        "This requirement is inapplicable",
                    ))
                    .button(self.operator(Button::new('b', "Bulk edit", Cmd::BulkTick)));
            }
            if let Some(cell) = cell {
                row = row.detail(cell_detail(cell, frozen)).open(
                    "Assertions",
                    Cmd::Go(Page::SpecCell(source, key.into(), id, column.clone())),
                );
                if let (Matrix::Frozen(run), [job]) = (source, cell.jobs.as_slice()) {
                    row = row.action('l', "Logs", run::logs(run, Some(*job), None));
                }
            } else if source == Matrix::Working
                && let Some((kind, id)) = column.split_once(':')
            {
                let section = if kind == "action" {
                    Section::Actions
                } else {
                    Section::Behaviors
                };
                row = row.open("Rule", Cmd::Go(Page::Detail(section, id.into())));
            }
            if source == Matrix::Working {
                row = row.button(self.operator(Button::new('v', "Cell state", Cmd::SetIntent)));
            }
            if let Some(expected) = matrix
                .product
                .as_ref()
                .and_then(|p| p.cell(&variant.config, column).1)
            {
                let checks = expected.behaviors.join(", ");
                let detail = format!(
                    "Expected behavior\n{}\n{}\n\n{}",
                    expected.text, checks, row.detail
                );
                row = row.detail(detail);
            }
            row = row.button(self.coordinator_draft('C', "Ask Coordinator", prompt));
            page.push(row);
        }
        page.table = Some(table);
        page
    }

    pub fn spec_cell(&self, source: Matrix, key: &str, row: &str, column: &str) -> Sheet {
        let absent = || Sheet::new("Assertions", "", "The cell is absent from this plan.");
        let Some(plan) = self.store.plan(source) else {
            return absent();
        };
        let Some(matrix) = plan.definition.matrices.iter().find(|m| m.key == key) else {
            return absent();
        };
        let Some((i, _)) = crate::state::matrix_row(&plan.definition, matrix, row) else {
            return absent();
        };
        let Some(j) = matrix.columns.iter().position(|c| c == column) else {
            return absent();
        };
        let cells = self.spec_grid(source, key);
        let Some(cell) = cells.get(i, j) else {
            return absent();
        };
        self.checks(source, plan, cell, &column_label(&plan.definition, column))
    }
}
