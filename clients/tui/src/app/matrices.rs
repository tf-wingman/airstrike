//! Resolve edits from the working table's stable identities at its displayed revision.
//! The caller supplies no hidden row or column numbers and frozen routes cannot edit.
use super::*;
use crate::state::{Matrix, matrix_row, matrix_row_id};
use crate::views::quantity;
use airstrike_model::{
    Access, CellIntent, MatrixVariant, SaveDefinition, SpecMatrix, TargetDetail,
};
use airstrike_sdk::{
    ProductWindow, column_label, intent_label, set_product_requirements, set_requirements,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const ROW: &str = "Selected row";
const COLUMN: &str = "Entire column";
const FILTER_COL: &str = "Column in matching rows";
const FILTER_ALL: &str = "All cells in matching rows";
const INTENTS: [Option<CellIntent>; 4] = [
    Some(CellIntent::Required),
    Some(CellIntent::Off),
    Some(CellIntent::NotApplicable),
    None,
];

struct Selection<'a> {
    matrix: &'a SpecMatrix,
    variant: std::borrow::Cow<'a, MatrixVariant>,
    row: usize,
    column: usize,
}

impl App {
    pub(super) fn editable_definition(&self) -> Result<&TargetDetail> {
        let detail = self.detail()?;
        ensure!(
            detail.target.access != Access::Viewer,
            "Operator access required"
        );
        ensure!(!detail.target.archived, "Unarchive the Target first");
        Ok(detail)
    }

    fn selection(&self) -> Result<Selection<'_>> {
        let Page::Spec(Matrix::Working, key) = &self.work.route.page else {
            bail!("Choose a working Spec Matrix");
        };
        let matrix = self
            .editable_definition()?
            .definition
            .matrices
            .iter()
            .find(|m| &m.key == key)
            .context("Matrix no longer available")?;
        let position = &self.work.route.position;
        let selected = self
            .work
            .sheet
            .selected(&position.cursor)
            .context("Choose a configuration")?;
        let (row, variant) = matrix_row(&self.detail()?.definition, matrix, &selected.id)
            .context("Configuration no longer available")?;
        let column = matrix
            .columns
            .iter()
            .position(|k| Some(k) == position.column.as_ref())
            .context("Choose a requirement column")?;
        Ok(Selection {
            matrix,
            row,
            column,
            variant,
        })
    }

    pub(super) fn tick_requirement(&mut self) -> Result<()> {
        let Selection {
            matrix,
            row,
            column,
            variant,
        } = self.selection()?;
        let intent = variant.cells.get(&matrix.columns[column]);
        let required = intent != Some(&CellIntent::Required);
        let mut body = self.working_copy()?;
        let draft = in_matrix(&mut body, &matrix.key)?;
        if let Some(product) = &mut draft.product {
            ensure!(
                intent != Some(&CellIntent::NotApplicable),
                "This requirement is inapplicable"
            );
            product.set_intent(
                &variant.config,
                &matrix.columns[column],
                Some(if required {
                    CellIntent::Required
                } else {
                    CellIntent::Off
                }),
            );
            draft.origin = Some(airstrike_model::Origin::Manual);
        } else {
            let edit =
                set_requirements(draft, &[row], &[column], required).map_err(anyhow::Error::msg)?;
            ensure!(edit.changed == 1, "This requirement is inapplicable");
        }
        body.reason = format!(
            "{} {} in {} · configuration {}",
            if required { "Tick" } else { "Untick" },
            matrix.columns[column],
            matrix.key,
            row + 1
        );
        self.work
            .queue
            .write(Change::Definition(Box::new(body)))
            .map_err(anyhow::Error::msg)
    }

    pub(super) fn working_copy(&self) -> Result<SaveDefinition> {
        let detail = self.editable_definition()?;
        Ok(SaveDefinition {
            revision: detail.target.revision,
            definition: detail.definition.clone(),
            reason: String::new(),
        })
    }

    pub(super) fn intent_dialog(&mut self) -> Result<()> {
        let Selection {
            matrix,
            column,
            variant,
            ..
        } = self.selection()?;
        let revision = self.detail()?.target.revision;
        let column = &matrix.columns[column];
        self.edit(
            Purpose::SetIntent(revision),
            Form::new(
                format!("Cell state · {column} · r{revision}"),
                json!(intent_label(variant.cells.get(column).copied())),
                vec![
                    Entry::new("", "State", Kind::choices(&INTENTS.map(intent_label)))
                        .help(crate::views::labels(&variant.config)),
                ],
            ),
        );
        Ok(())
    }

    pub(super) fn set_intent(&self, revision: i32, label: &str) -> Result<Change> {
        let mut body = self.working_copy()?;
        ensure!(
            revision == body.revision,
            "Revision changed. Reopen the cell."
        );
        let Selection {
            matrix,
            row,
            column,
            variant,
        } = self.selection()?;
        let intent = INTENTS
            .into_iter()
            .find(|&intent| intent_label(intent) == label)
            .context("Choose a cell state.")?;
        let column = &matrix.columns[column];
        let draft = in_matrix(&mut body, &matrix.key)?;
        ensure!(variant.cells.get(column).copied() != intent, "No changes.");
        if let Some(product) = &mut draft.product {
            product.set_intent(&variant.config, column, intent);
        } else if let Some(intent) = intent {
            draft.variants[row].cells.insert(column.clone(), intent);
        } else {
            draft.variants[row].cells.remove(column);
        }
        draft.origin = Some(airstrike_model::Origin::Manual);
        body.reason = format!(
            "Set {column} to {label} in {} · configuration {}",
            matrix.key,
            row + 1
        );
        Ok(Change::Definition(Box::new(body)))
    }

    pub(super) fn bulk_dialog(&mut self) -> Result<()> {
        let selection = self.selection()?;
        let revision = self.detail()?.target.revision;
        let mut scopes = vec![ROW, COLUMN];
        if !self.work.route.position.filter.is_empty() {
            scopes.extend([FILTER_COL, FILTER_ALL]);
        }
        let summary = format!(
            "Matching rows  {} of {} · Filters cover the displayed block. Entire column includes hidden rows.",
            self.work.sheet.rows.len(),
            selection
                .matrix
                .totals(&self.detail()?.definition)
                .map_err(anyhow::Error::msg)?
                .rows
        );
        self.edit(
            Purpose::BulkTick(revision),
            Form::new(
                format!("Edit requirements · {} · r{revision}", selection.matrix.key),
                json!({"scope":ROW,"change":"Tick"}),
                vec![
                    Entry::new("scope", "Apply to", Kind::choices(&scopes)).help(summary),
                    Entry::new("change", "Change", Kind::choices(&["Tick", "Untick"]))
                        .help("Inapplicable cells keep their state."),
                ],
            )
            .submit_label("Review"),
        );
        Ok(())
    }

    pub(super) fn confirm_bulk(&mut self, revision: i32, value: Value) -> Result<()> {
        ensure!(
            self.detail()?.target.revision == revision,
            "Revision changed. Reopen the selection."
        );
        let Selection {
            matrix,
            row,
            column,
            variant,
        } = self.selection()?;
        let scope = value["scope"].as_str().context("Choose the rows to edit")?;
        let required = match value["change"].as_str() {
            Some("Tick") => true,
            Some("Untick") => false,
            _ => bail!("Choose Tick or Untick"),
        };
        let mut window = if matrix.product.is_some() && scope != COLUMN {
            Some(
                ProductWindow::read(&self.detail()?.definition, matrix, row)
                    .map_err(anyhow::Error::msg)?,
            )
        } else {
            None
        };
        let visible = window.as_ref().map_or(matrix, |w| &w.table);
        let rows = match scope {
            ROW => vec![row - window.as_ref().map_or(0, |w| w.offset)],
            COLUMN => (0..matrix.variants.len()).collect(),
            FILTER_COL | FILTER_ALL => {
                let keys: HashSet<_> = self.work.sheet.keys().into_iter().collect();
                visible
                    .variants
                    .iter()
                    .enumerate()
                    .filter_map(|(i, v)| {
                        keys.contains(matrix_row_id(&v.config).as_str())
                            .then_some(i)
                    })
                    .collect()
            }
            _ => bail!("Choose a scope"),
        };
        let columns = match scope {
            ROW | FILTER_ALL => (0..matrix.columns.len()).collect::<Vec<_>>(),
            _ => vec![column],
        };
        let mut body = self.working_copy()?;
        let description = match scope {
            ROW => crate::views::labels(&variant.config),
            FILTER_ALL => format!("Filter  {}", self.work.route.position.filter),
            _ => column_label(&body.definition, &matrix.columns[column]),
        };
        let (edit, row_count) = if let Some(w) = &mut window {
            let edit = set_requirements(&mut w.table, &rows, &columns, required)
                .map_err(anyhow::Error::msg)?;
            let draft = in_matrix(&mut body, &matrix.key)?;
            let product = draft.product.as_mut().context("Matrix format changed")?;
            for &r in &rows {
                let variant = &w.table.variants[r];
                for &c in &columns {
                    let key = &matrix.columns[c];
                    let intent = variant.cells.get(key).copied();
                    if product.cell(&variant.config, key).0 != intent.into() {
                        product.set_intent(&variant.config, key, intent);
                    }
                }
            }
            draft.origin = Some(airstrike_model::Origin::Manual);
            (edit, rows.len())
        } else if matrix.product.is_some() {
            let total = matrix
                .totals(&body.definition)
                .map_err(anyhow::Error::msg)?
                .rows;
            let edit = set_product_requirements(
                &mut body.definition,
                &matrix.key,
                &Default::default(),
                std::slice::from_ref(&matrix.columns[column]),
                required,
            )
            .map_err(anyhow::Error::msg)?;
            (edit, total.try_into()?)
        } else {
            let edit = set_requirements(
                in_matrix(&mut body, &matrix.key)?,
                &rows,
                &columns,
                required,
            )
            .map_err(anyhow::Error::msg)?;
            (edit, rows.len())
        };
        ensure!(
            edit.changed > 0,
            "No changes. Skipped as inapplicable  {}",
            edit.skipped
        );
        let verb = if required { "Tick" } else { "Untick" };
        let changes = quantity(edit.changed, "cell");
        body.reason = format!("{verb} {changes} in {} · {scope}", matrix.key);
        self.confirm(
            format!("{verb} requirements · {} · r{revision}", matrix.key),
            format!(
                "{scope} · {description}\n{} × {}\n\n{changes} will change.\nSkipped as inapplicable  {}\n\nExisting plans keep their requirements.",
                quantity(row_count, "row"),
                quantity(columns.len(), "column"),
                edit.skipped
            ),
            Change::Definition(Box::new(body)),
        );
        Ok(())
    }
}

fn in_matrix<'a>(body: &'a mut SaveDefinition, key: &str) -> Result<&'a mut SpecMatrix> {
    body.definition
        .matrices
        .iter_mut()
        .find(|m| m.key == key)
        .context("Matrix no longer available")
}
