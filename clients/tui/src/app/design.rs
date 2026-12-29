//! Matrix layout and variant generation. Match decisions by dimension values
//! and column references. A split or merge never guesses which ticks to copy.
use super::*;
use crate::{
    state::{Matrix, MatrixDraft},
    views::quantity,
};
use airstrike_model::{CellIntent, Definition, Origin, SpecMatrix};
use airstrike_sdk::generate_variants;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const KEEP: &str = "Keep existing rows only";
const UNDECIDED: &str = "Generate undecided";
const ON: &str = "Generate ticked";
const OFF: &str = "Generate unticked";

fn form(def: &Definition, mode: &MatrixDraft, revision: i32) -> Result<Form> {
    let mut fields = vec![];
    let (title, matrix) = match mode {
        MatrixDraft::New => {
            fields.push(Entry::new("layout.key", "Key", Kind::Text).required());
            ("Add Spec Matrix".into(), SpecMatrix::default())
        }
        MatrixDraft::Edit(key) | MatrixDraft::Generate(key) => {
            let m = def
                .matrices
                .iter()
                .find(|m| &m.key == key)
                .context("Matrix no longer available")?;
            let verb = if matches!(mode, MatrixDraft::Generate(_)) {
                "Generate variants"
            } else {
                "Edit matrix"
            };
            let layout = SpecMatrix {
                key: key.clone(),
                name: m.name.clone(),
                description: m.description.clone(),
                dimensions: m.dimensions.clone(),
                values: m.values.clone(),
                columns: m.columns.clone(),
                ..Default::default()
            };
            (format!("{verb} · {key}"), layout)
        }
    };
    let mut fills = vec![UNDECIDED, ON, OFF];
    if !matches!(mode, MatrixDraft::Generate(_)) {
        let dimensions = def
            .dimensions
            .iter()
            .map(|d| d.key.as_str())
            .collect::<Vec<_>>();
        let columns = def
            .actions
            .iter()
            .map(|a| format!("action:{}", a.key))
            .chain(def.behaviors.iter().map(|b| format!("behavior:{}", b.key)))
            .collect::<Vec<_>>();
        fields.extend([
            Entry::new("layout.name", "Display name", Kind::Text).required(),
            Entry::new("layout.description", "Purpose", Kind::Multiline),
            Entry::new("layout.dimensions", "Dimensions", Kind::List).help(format!(
                "Blank for one base row. Available  {}",
                dimensions.join(", ")
            )),
            Entry::new("layout.columns", "Columns", Kind::List).help(format!(
                "Use actions or individual behaviors. Available  {}",
                columns.join(", ")
            )),
            Entry::new("layout.values", "Value subsets", Kind::Json)
                .help(r#"{} includes all values. To narrow one dimension use {"os":["Linux"]}."#),
        ]);
        if matches!(mode, MatrixDraft::Edit(_)) {
            fills.insert(0, KEEP);
        } else {
            fills.push(KEEP);
        }
    }
    fields.push(
        Entry::new("fill", "New variants", Kind::choices(&fills))
            .help("Generate missing combinations. Existing decisions stay with exact matches."),
    );
    Ok(Form::new(
        format!("{title} · r{revision}"),
        json!({"layout": matrix, "fill": fills[0]}),
        fields,
    )
    .submit_label("Review"))
}

fn check_columns(def: &Definition, columns: &[String]) -> Result<()> {
    let mut unique = HashSet::new();
    for column in columns {
        ensure!(unique.insert(column), "Duplicate column {column}");
        match column.split_once(':') {
            Some(("action", key)) if def.actions.iter().any(|a| a.key == key) => {}
            Some(("behavior", key)) => {
                let behavior = def
                    .behaviors
                    .iter()
                    .find(|b| b.key == key)
                    .with_context(|| format!("Unknown behavior {key}"))?;
                ensure!(
                    !columns.contains(&format!("action:{}", behavior.action)),
                    "Choose action {} or its individual behaviors.",
                    behavior.action
                );
            }
            _ => bail!("Use an existing action:key or behavior:key for {column}"),
        }
    }
    Ok(())
}

fn decisions(matrix: &SpecMatrix) -> usize {
    matrix.variants.iter().map(|v| v.cells.len()).sum()
}

fn ticks(matrix: &SpecMatrix) -> usize {
    matrix
        .variants
        .iter()
        .flat_map(|v| v.cells.values())
        .filter(|&&i| i == CellIntent::Required)
        .count()
}

/// Drop only rows or columns explicitly excluded by the new layout.
fn retain_matches(layout: &mut SpecMatrix, old: &SpecMatrix) {
    let columns = layout.columns.iter().collect::<HashSet<_>>();
    layout.variants = old
        .variants
        .iter()
        .filter(|row| {
            row.config.len() == layout.dimensions.len()
                && layout.dimensions.iter().all(|key| {
                    row.config.get(key).is_some_and(|v| {
                        layout
                            .values
                            .get(key)
                            .is_none_or(|allowed| allowed.contains(v))
                    })
                })
        })
        .cloned()
        .collect();
    for row in &mut layout.variants {
        row.cells.retain(|k, _| columns.contains(k));
    }
}

impl App {
    fn working_matrix_page(&self) -> Result<()> {
        ensure!(
            matches!(
                self.work.route.page,
                Page::Matrix(Matrix::Working) | Page::Spec(Matrix::Working, _)
            ),
            "Choose a working Spec Matrix"
        );
        Ok(())
    }

    pub(super) fn design_matrix(&mut self, mode: MatrixDraft) -> Result<()> {
        self.working_matrix_page()?;
        let detail = self.editable_definition()?;
        let revision = detail.target.revision;
        let form = form(&detail.definition, &mode, revision)?;
        self.edit(Purpose::Design(revision, mode), form);
        Ok(())
    }

    pub(super) fn retire_matrix(&mut self, key: String) -> Result<()> {
        self.working_matrix_page()?;
        let detail = self.editable_definition()?;
        let revision = detail.target.revision;
        let active = detail
            .definition
            .cases
            .iter()
            .filter(|c| !c.disabled)
            .count();
        if detail.definition.matrices.len() > 1 || active == 0 {
            return self.confirm_retirement(revision, &key, false);
        }
        self.edit(
            Purpose::RetireMatrix(revision, key.clone()),
            Form::new(
                format!("Retire final matrix · {key} · r{revision}"),
                json!({"disable":false}),
                vec![Entry::new("disable", "Disable active cases", Kind::Toggle).help(format!(
                    "Removing the final matrix would permit {} to run across all shared dimensions.",
                    quantity(active, "case")
                ))],
            ).submit_label("Review"),
        );
        Ok(())
    }

    pub(super) fn confirm_retirement(
        &mut self,
        revision: i32,
        key: &str,
        disable: bool,
    ) -> Result<()> {
        self.working_matrix_page()?;
        let mut body = self.working_copy()?;
        ensure!(
            body.revision == revision,
            "Revision changed. Reopen the matrix."
        );
        let def = &mut body.definition;
        let i = def
            .matrices
            .iter()
            .position(|m| m.key == key)
            .context("Matrix no longer available")?;
        let matrix = def.matrices.remove(i);
        let mut impact = "Cases keep their current settings.".to_owned();
        body.reason = format!("Retire Spec Matrix {key}");
        if def.matrices.is_empty() {
            let mut count = 0;
            for case in def.cases.iter_mut().filter(|c| !c.disabled) {
                ensure!(
                    disable,
                    "Choose to disable active cases or cancel retirement."
                );
                case.disabled = true;
                case.origin = Origin::Manual;
                count += 1;
            }
            if count > 0 {
                impact = format!(
                    "Also disable {} to prevent implicit coverage.",
                    quantity(count, "case")
                );
                body.reason.push_str(" and disable active cases");
            }
        }
        self.confirm(
            format!("Retire matrix · {key} · r{revision}"),
            format!(
                "{impact}\n\nRemove {} and {} from the working definition.\nExisting runs and prior revisions remain available.",
                quantity(matrix.variants.len(), "variant"),
                quantity(ticks(&matrix), "tick")
            ),
            Change::Definition(Box::new(body)),
        );
        Ok(())
    }

    pub(super) fn confirm_design(
        &mut self,
        revision: i32,
        mode: &MatrixDraft,
        mut value: Value,
    ) -> Result<()> {
        self.working_matrix_page()?;
        let mut body = self.working_copy()?;
        ensure!(
            body.revision == revision,
            "Revision changed. Reopen the matrix."
        );
        let def = &mut body.definition;
        let first = def.matrices.is_empty();
        let mut layout: SpecMatrix = serde_json::from_value(value["layout"].take())?;
        let key = layout.key.clone();
        check_columns(def, &layout.columns)?;
        let index = def.matrices.iter().position(|m| m.key == key);
        let (verb, index) = match mode {
            MatrixDraft::New => {
                ensure!(index.is_none(), "Matrix {key} already exists.");
                def.matrices.push(SpecMatrix::default());
                ("Add", def.matrices.len() - 1)
            }
            MatrixDraft::Edit(original) | MatrixDraft::Generate(original) => {
                ensure!(original == &key, "The matrix key cannot change.");
                ("Update", index.context("Matrix no longer available")?)
            }
        };
        let old = &def.matrices[index];
        retain_matches(&mut layout, old);
        let removed = old.variants.len() - layout.variants.len();
        let lost = decisions(old) - decisions(&layout);
        let before = ticks(old);
        layout.origin = old.origin;
        let changed = &layout != old;
        layout.origin = Some(Origin::Manual);
        def.matrices[index] = layout;
        let added = match value["fill"].as_str() {
            Some(KEEP) => 0,
            Some(fill) => {
                let default = match fill {
                    ON => Some(CellIntent::Required),
                    OFF => Some(CellIntent::Off),
                    UNDECIDED => None,
                    _ => bail!("Select the default for new variants."),
                };
                generate_variants(def, &key, default).map_err(anyhow::Error::msg)?
            }
            None => bail!("Choose how to handle new variants."),
        };
        ensure!(
            changed || added > 0,
            "No changes. Existing rows keep their decisions."
        );
        let matrix = &def.matrices[index];
        let warning = if first {
            "This first matrix limits future plans to ticked requirements."
        } else if lost > 0 {
            "Removed rows and columns lose their decisions in this revision."
        } else {
            "Existing plans keep their requirements."
        };
        body.reason = format!("{verb} Spec Matrix {key} · +{added} / −{removed} variants");
        self.confirm(
            format!("{verb} matrix · {key} · r{revision}"),
            format!(
                "{}\n{} × {}\nVariants  +{added} / −{removed}\nRequired  {before} → {}\nDecisions removed  {lost}\n\n{warning}",
                matrix.name, quantity(matrix.variants.len(), "row"), quantity(matrix.columns.len(), "column"), ticks(matrix)
            ),
            Change::Definition(Box::new(body)),
        );
        Ok(())
    }
}
