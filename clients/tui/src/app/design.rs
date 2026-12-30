//! Matrix layout and configuration generation. Match decisions by parameter values
//! and column references. A split or merge never guesses which ticks to copy.
use super::*;
use crate::{
    state::{Matrix, MatrixDraft},
    views::quantity,
};
use airstrike_model::{CellIntent, Definition, MatrixProfiles, Origin, SpecMatrix};
use airstrike_sdk::{generate_product, generate_variants};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const INHERIT: &str = "Keep current default";
const KEEP: &str = "Keep existing rows only";
const AUTO: &str = "Update rows on value changes";
const UNDECIDED: &str = "Generate undecided";
const ON: &str = "Generate ticked";
const OFF: &str = "Generate unticked";

fn form(def: &Definition, mode: &MatrixDraft, revision: i32) -> Result<Form> {
    let mut fields = vec![];
    let mut product = false;
    let (title, matrix) = match mode {
        MatrixDraft::New => {
            fields.push(Entry::new("layout.key", "Key", Kind::Text).required());
            ("Add Spec Matrix".into(), SpecMatrix::default())
        }
        MatrixDraft::Edit(key) | MatrixDraft::Generate(key) | MatrixDraft::OneVariant(key) => {
            let m = def
                .matrices
                .iter()
                .find(|m| &m.key == key)
                .context("Matrix no longer available")?;
            product = m.product.is_some();
            ensure!(
                !product || matches!(mode, MatrixDraft::Edit(_)),
                "This matrix already contains all supported combinations."
            );
            let verb = match mode {
                MatrixDraft::Generate(_) => "Generate configurations",
                MatrixDraft::OneVariant(_) => "Add configuration",
                _ => "Edit matrix",
            };
            let layout = SpecMatrix {
                key: key.clone(),
                name: m.name.clone(),
                description: m.description.clone(),
                dimensions: m.dimensions.clone(),
                values: m.values.clone(),
                profiles: m.profiles.clone(),
                columns: m.columns.clone(),
                ..Default::default()
            };
            (format!("{verb} · {key}"), layout)
        }
    };
    let mut fills = vec![UNDECIDED, ON, OFF];
    if matches!(mode, MatrixDraft::New | MatrixDraft::Edit(_)) {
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
            Entry::new("layout.dimensions", "Parameters", Kind::List).help(format!(
                "Blank for one base row. Available  {}",
                dimensions.join(", ")
            )),
            Entry::new("layout.columns", "Columns", Kind::List).help(format!(
                "Choose operations or individual expected behaviors. Available  {}",
                columns.join(", ")
            )),
            Entry::new("layout.values", "Value subsets", Kind::Json)
                .help(r#"{} includes all values. To narrow one parameter use {"os":["Linux"]}."#),
        ]);
        if matches!(mode, MatrixDraft::Edit(_)) {
            if product {
                fills.insert(0, INHERIT);
            } else {
                fills.splice(0..0, [AUTO, KEEP]);
            }
        } else {
            fills.push(KEEP);
        }
    }
    let mut data = json!({"layout": matrix, "fill": fills[0]});
    let hint = if matches!(mode, MatrixDraft::OneVariant(_)) {
        for (i, key) in matrix.dimensions.iter().enumerate() {
            let axis = def
                .dimensions
                .iter()
                .find(|d| d.key == *key)
                .context("Unknown parameter")?;
            let choices = matrix.values.get(key).unwrap_or(&axis.values);
            // Use local field IDs. Parameter keys may themselves contain dots.
            let path = format!("d{i}");
            data[&path] = json!(choices.first().context("No parameter values available")?);
            fields.push(Entry::new(path, key, Kind::choices(choices)).help(&axis.name));
        }
        "Add one row. The defaults apply only to this configuration."
    } else if product {
        "Changes to the default affect every inherited cell. Existing overrides stay with exact coordinates."
    } else if matches!(mode, MatrixDraft::Edit(_)) {
        "Changing value subsets adds supported rows unticked. Review removals before saving."
    } else {
        "Generate supported combinations. Existing decisions stay with exact matches."
    };
    fields.push(
        Entry::new(
            "fill",
            if product {
                "Matrix default"
            } else {
                "New configurations"
            },
            Kind::choices(&fills),
        )
        .help(hint),
    );
    Ok(Form::new(format!("{title} · r{revision}"), data, fields).submit_label("Review"))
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
                    .with_context(|| format!("Unknown expected behavior {key}"))?;
                ensure!(
                    !columns.contains(&format!("action:{}", behavior.action)),
                    "Choose operation {} or its individual expected behaviors.",
                    behavior.action
                );
            }
            _ => bail!("Use an existing action:key or behavior:key for {column}"),
        }
    }
    Ok(())
}

fn decisions(matrix: &SpecMatrix) -> usize {
    if let Some(p) = &matrix.product {
        return p.columns.len() + p.overrides.values().map(|cells| cells.len()).sum::<usize>();
    }
    matrix.variants.iter().map(|v| v.cells.len()).sum()
}

/// Drop only rows or columns explicitly excluded by the new layout.
fn retain_matches(layout: &mut SpecMatrix, old: &SpecMatrix) {
    let columns = layout.columns.iter().collect::<HashSet<_>>();
    if let Some(mut p) = old.product.clone() {
        p.columns.retain(|key, _| columns.contains(key));
        p.overrides.retain(|config, cells| {
            cells.retain(|key, _| columns.contains(key));
            !cells.is_empty()
                && config.len() == layout.dimensions.len()
                && layout.dimensions.iter().all(|k| {
                    config.get(k).is_some_and(|v| {
                        layout
                            .values
                            .get(k)
                            .is_none_or(|allowed| allowed.contains(v))
                    })
                })
        });
        layout.product = Some(p);
        return;
    }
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
                vec![Entry::new("disable", "Disable test cases", Kind::Toggle).help(format!(
                    "Removing the final matrix would permit {} to run across all shared parameters.",
                    quantity(active, "test case")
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
        let total = matrix.totals(def).map_err(anyhow::Error::msg)?;
        let mut impact = "Test cases keep their current settings.".to_owned();
        body.reason = format!("Retire Spec Matrix {key}");
        if def.matrices.is_empty() {
            let mut count = 0;
            for case in def.cases.iter_mut().filter(|c| !c.disabled) {
                ensure!(
                    disable,
                    "Choose to disable active test cases or cancel retirement."
                );
                case.disabled = true;
                case.origin = Origin::Manual;
                count += 1;
            }
            if count > 0 {
                impact = format!(
                    "Also disable {} to prevent implicit coverage.",
                    quantity(count, "test case")
                );
                body.reason.push_str(" and disable active test cases");
            }
        }
        self.confirm(
            format!("Retire matrix · {key} · r{revision}"),
            format!(
                "{impact}\n\nRemove {} and {} from the working definition.\nExisting runs and prior revisions remain available.",
                quantity(total.rows.try_into()?, "configuration"),
                quantity(total.required.try_into()?, "tick")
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
            MatrixDraft::Edit(original)
            | MatrixDraft::Generate(original)
            | MatrixDraft::OneVariant(original) => {
                ensure!(original == &key, "The matrix key cannot change.");
                ("Update", index.context("Matrix no longer available")?)
            }
        };
        let old = &def.matrices[index];
        for profile in &layout.profiles {
            for key in profile.when.keys() {
                ensure!(
                    layout.dimensions.contains(key),
                    "Keep the parameter {key} used by the matrix profiles."
                );
            }
        }
        let values_changed = old.values != layout.values;
        retain_matches(&mut layout, old);
        let before = old.totals(def).map_err(anyhow::Error::msg)?;
        let overlap = if old.product.is_none() {
            layout.variants.len() as u64
        } else if old.dimensions.len() != layout.dimensions.len()
            || old
                .dimensions
                .iter()
                .any(|k| !layout.dimensions.contains(k))
        {
            0
        } else {
            layout
                .product_index(def, &old.values)
                .map_err(anyhow::Error::msg)?
                .total()
                .context("Narrow the matrix to count rows")?
        };
        let removed = before.rows - overlap;
        let was_product = old.product.is_some();
        let lost = decisions(old) - decisions(&layout);
        layout.origin = old.origin;
        let changed = &layout != old;
        layout.origin = Some(Origin::Manual);
        def.matrices[index] = layout;
        match value["fill"].as_str() {
            Some(INHERIT) if was_product => 0,
            Some(KEEP) => 0,
            Some(AUTO) if !values_changed => 0,
            Some(fill) => {
                let default = match fill {
                    ON => Some(CellIntent::Required),
                    OFF | AUTO => Some(CellIntent::Off),
                    UNDECIDED => None,
                    _ => bail!("Select the default for new configurations."),
                };
                if matches!(mode, MatrixDraft::OneVariant(_)) {
                    generate_one(def, index, &value, default)?
                } else if let Some(product) = &mut def.matrices[index].product {
                    product.default = default.into();
                    0
                } else if fill == AUTO && matches!(mode, MatrixDraft::Edit(_)) {
                    generate_variants(def, &key, default).map_err(anyhow::Error::msg)?
                } else {
                    generate_product(def, &key, default).map_err(anyhow::Error::msg)?
                }
            }
            None => bail!("Choose how to handle new configurations."),
        };
        let matrix = &def.matrices[index];
        let after = matrix.totals(def).map_err(anyhow::Error::msg)?;
        let added = after
            .rows
            .checked_sub(overlap)
            .context("Review the matrix selection.")?;
        ensure!(
            changed
                || added > 0
                || self
                    .detail()?
                    .definition
                    .matrices
                    .get(index)
                    .is_some_and(|old| old.product != matrix.product),
            "No changes. Existing rows keep their decisions."
        );
        let row = if matches!(mode, MatrixDraft::OneVariant(_)) {
            format!(
                "\n{}",
                crate::views::labels(
                    &matrix
                        .variants
                        .last()
                        .context("No new configuration")?
                        .config
                )
            )
        } else {
            String::new()
        };
        let warning = if first {
            "This first matrix limits future plans to ticked requirements."
        } else if lost > 0 {
            "Removed rows and columns lose their decisions in this revision."
        } else {
            "Existing plans keep their requirements."
        };
        body.reason = format!("{verb} Spec Matrix {key} · +{added} / −{removed} configurations");
        self.confirm(
            format!("{verb} matrix · {key} · r{revision}"),
            format!(
                "{}{row}\n{} × {}\nConfigurations  +{added} / −{removed}\nRequired  {} → {}\nDecisions removed  {lost}\n\n{warning}",
                matrix.name, quantity(after.rows.try_into()?, "row"), quantity(matrix.columns.len(), "column"), before.required, after.required
            ),
            Change::Definition(Box::new(body)),
        );
        Ok(())
    }
}

/// Narrow the generator to exactly one combination for this call. The
/// matrix's full domains must still be available on future generations.
fn generate_one(
    def: &mut Definition,
    index: usize,
    values: &Value,
    default: Option<CellIntent>,
) -> Result<usize> {
    let matrix = &mut def.matrices[index];
    let key = matrix.key.clone();
    let profiles = MatrixProfiles::new(&matrix.profiles).map_err(anyhow::Error::msg)?;
    let mut candidates = profiles.all();
    let mut selected = airstrike_model::Filters::new();
    for (i, dim) in matrix.dimensions.iter().enumerate() {
        let choice = values[format!("d{i}")]
            .as_str()
            .context("Choose a parameter value")?
            .to_owned();
        if let Some(allowed) = matrix.values.get(dim) {
            ensure!(
                allowed.contains(&choice),
                "Value outside the matrix subset."
            );
        }
        candidates = profiles.narrow(candidates, dim, &choice);
        selected.insert(dim.clone(), vec![choice]);
    }
    ensure!(
        !candidates.is_empty(),
        "No matrix profile supports this combination."
    );
    let domains = std::mem::replace(&mut matrix.values, selected);
    let result = generate_variants(def, &key, default);
    def.matrices[index].values = domains;
    let count = result.map_err(anyhow::Error::msg)?;
    ensure!(
        count == 1,
        "This configuration already exists or an invalid-combination rule excludes it."
    );
    Ok(count)
}
