use super::{emit, execution::parse_filter};
use airstrike_sdk::{Client, MatrixEdit, SpecGrid, generate_variants, model::*, set_requirements};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Args)]
pub struct MatrixArgs {
    target: Uuid,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show the full table. With --run, use that run's revision and evidence.
    Show {
        key: String,
        #[arg(long)]
        run: Option<Uuid>,
    },
    /// Require the selected applicable cells.
    Tick(Selection),
    /// Leave the selected applicable cells outside this matrix's scope.
    Untick(Selection),
    /// Add supported Configurations and preserve existing decisions.
    Generate {
        #[command(flatten)]
        edit: Edit,
        /// Default scope for newly generated Configurations.
        #[arg(long, value_enum, default_value = "undecided")]
        fill: Fill,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Fill {
    Undecided,
    Required,
    Off,
}

#[derive(Args)]
struct Edit {
    /// Key of the matrix to update.
    key: String,
    /// Working revision used to review these rows and columns.
    #[arg(long, value_parser=clap::value_parser!(i32).range(1..))]
    revision: i32,
    /// Include the reason in the Target's revision history.
    #[arg(long)]
    reason: String,
    /// Report change counts without saving a new revision.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct Selection {
    #[command(flatten)]
    edit: Edit,
    /// Select matching Configurations. Repeat for more Parameters or values.
    #[arg(long, value_name="PARAMETER=VALUE", value_parser=parse_filter,
        required_unless_present="all_rows", conflicts_with="all_rows")]
    when: Vec<(String, String)>,
    /// Include every Configuration.
    #[arg(long)]
    all_rows: bool,
    /// Use action:KEY for an Operation or behavior:KEY for an Expected Behavior. Repeat to select several.
    #[arg(
        long = "column",
        required_unless_present = "all_columns",
        conflicts_with = "all_columns"
    )]
    columns: Vec<String>,
    /// Include every Operation and Expected Behavior column.
    #[arg(long)]
    all_columns: bool,
}

impl Selection {
    fn apply(&self, matrix: &mut SpecMatrix, required: bool) -> Result<MatrixEdit> {
        let mut filters = Filters::new();
        for (dim, value) in &self.when {
            ensure!(
                matrix.dimensions.contains(dim),
                "Unknown parameter '{dim}' in this matrix"
            );
            ensure!(
                matrix
                    .variants
                    .iter()
                    .any(|row| row.config.get(dim) == Some(value)),
                "No configuration has that value for '{dim}'"
            );
            filters.entry(dim.clone()).or_default().push(value.clone());
        }
        let rows: Vec<_> = matrix
            .variants
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                filters
                    .iter()
                    .all(|(dim, values)| row.config.get(dim).is_some_and(|v| values.contains(v)))
            })
            .map(|(i, _)| i)
            .collect();
        ensure!(!rows.is_empty(), "No matching configurations");
        let columns = if self.all_columns {
            (0..matrix.columns.len()).collect::<Vec<_>>()
        } else {
            self.columns
                .iter()
                .map(|key| {
                    matrix
                        .columns
                        .iter()
                        .position(|c| c == key)
                        .with_context(|| format!("Unknown matrix column '{key}'"))
                })
                .collect::<Result<Vec<_>>>()?
        };
        ensure!(!columns.is_empty(), "No matching columns");
        set_requirements(matrix, &rows, &columns, required).map_err(anyhow::Error::msg)
    }
}

impl Edit {
    async fn apply(
        &self,
        client: &Client,
        target: Uuid,
        change: impl FnOnce(&mut Definition) -> Result<(MatrixEdit, usize)>,
    ) -> Result<()> {
        // Reconstruct a replay from the exact base revision even if an
        // earlier delivery succeeded and advanced the working definition.
        let mut definition = client.revision(target, self.revision).await?;
        let (cells, added) = change(&mut definition)?;
        let save = !self.dry_run && (added > 0 || cells.changed > 0);
        let mut revision = self.revision;
        if save {
            let body = SaveDefinition {
                revision,
                definition,
                reason: self.reason.clone(),
            };
            revision = client.save_definition(target, &body).await?.target.revision;
        }
        emit(&json!({
            "target":target, "matrix":self.key, "base_revision":self.revision,
            "revision":revision, "saved":save, "added_variants":added,
            "changed_cells":cells.changed, "skipped_cells":cells.skipped,
        }))
    }
}

fn summary(matrix: &SpecMatrix) -> Result<Value> {
    let mut required = 0;
    let mut off = 0;
    let mut inapplicable = 0;
    for intent in matrix.variants.iter().flat_map(|v| v.cells.values()) {
        match intent {
            CellIntent::Required => required += 1,
            CellIntent::Off => off += 1,
            CellIntent::NotApplicable => inapplicable += 1,
        }
    }
    let total = matrix.variants.len() * matrix.columns.len();
    let undecided = total
        .checked_sub(required + off + inapplicable)
        .context("Matrix contains more cell decisions than declared cells")?;
    Ok(json!({
        "key": matrix.key, "name": matrix.name, "description": matrix.description,
        "dimensions": matrix.dimensions, "columns": matrix.columns.len(),
        "variants": matrix.variants.len(), "required": required, "off": off,
        "not_applicable": inapplicable, "undecided": undecided,
    }))
}

fn find<'a>(def: &'a Definition, key: &str) -> Result<&'a SpecMatrix> {
    def.matrices
        .iter()
        .find(|m| m.key == key)
        .context("Unknown Spec Matrix in this revision")
}

impl MatrixArgs {
    pub async fn execute(self, client: &Client) -> Result<()> {
        let target = self.target;
        let required = matches!(self.command, Some(Command::Tick(_)));
        match self.command {
            None => {
                let detail = client.target(target).await?;
                let tables = detail
                    .definition
                    .matrices
                    .iter()
                    .map(summary)
                    .collect::<Result<Vec<_>>>()?;
                emit(
                    &json!({"target":target, "revision":detail.target.revision, "matrices":tables}),
                )
            }
            Some(Command::Show { key, run: None }) => {
                let detail = client.target(target).await?;
                let table = find(&detail.definition, &key)?;
                emit(&json!({"target":target,"revision":detail.target.revision,"matrix":table}))
            }
            Some(Command::Show { key, run: Some(id) }) => {
                let run = client.run(target, id).await?;
                let table = find(&run.plan.definition, &key)?;
                let grid = SpecGrid::execution(&run, &key);
                let results: Vec<_> = grid
                    .iter()
                    .map(|((_, col), cell)| {
                        json!({
                            "column":table.columns[col], "status":cell.status_label(), "cell":cell,
                        })
                    })
                    .collect();
                emit(
                    &json!({"target":target,"revision":run.plan.revision,"run":id,
                    "matrix":table,"results":results,"truncated":run.plan.truncated}),
                )
            }
            Some(Command::Tick(selection) | Command::Untick(selection)) => {
                selection
                    .edit
                    .apply(client, target, |def| {
                        let matrix = def
                            .matrices
                            .iter_mut()
                            .find(|m| m.key == selection.edit.key)
                            .context("Unknown Spec Matrix in this revision")?;
                        Ok((selection.apply(matrix, required)?, 0))
                    })
                    .await
            }
            Some(Command::Generate { edit, fill }) => {
                let default = match fill {
                    Fill::Undecided => None,
                    Fill::Required => Some(CellIntent::Required),
                    Fill::Off => Some(CellIntent::Off),
                };
                edit.apply(client, target, |def| {
                    let added =
                        generate_variants(def, &edit.key, default).map_err(anyhow::Error::msg)?;
                    let changed = find(def, &edit.key)?
                        .variants
                        .iter()
                        .rev()
                        .take(added)
                        .map(|row| row.cells.len())
                        .sum();
                    Ok((
                        MatrixEdit {
                            changed,
                            skipped: 0,
                        },
                        added,
                    ))
                })
                .await
            }
        }
    }
}
