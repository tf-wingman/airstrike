use super::{emit, execution::parse_filter};
use airstrike_sdk::{
    Client, MatrixEdit, SpecGrid, generate_product, model::*, set_product_requirements,
    set_requirements,
};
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
    /// Compare exact Target revisions without generating the Cartesian products.
    Diff {
        #[arg(long, value_parser=clap::value_parser!(i32).range(1..))]
        from: i32,
        #[arg(long, value_parser=clap::value_parser!(i32).range(1..))]
        to: i32,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 64, value_parser=clap::value_parser!(u32).range(1..=512))]
        limit: u32,
    },
    /// Show the full table. With --run, use that run's revision and evidence.
    Show {
        key: String,
        #[arg(long)]
        run: Option<Uuid>,
    },
    /// Resolve one page of configurations with effective decisions and expectations.
    Page {
        key: String,
        #[arg(long, value_parser=clap::value_parser!(i32).range(1..))]
        revision: i32,
        #[arg(long, default_value_t = 0)]
        offset: u64,
        #[arg(long,default_value_t = 64,value_parser=clap::value_parser!(u32).range(1..=512))]
        limit: u32,
        #[arg(long, value_name="PARAMETER=VALUE", value_parser=parse_filter)]
        when: Vec<(String, String)>,
        #[arg(long = "column")]
        columns: Vec<String>,
    },
    /// Require the selected applicable cells.
    Tick(Selection),
    /// Leave the selected applicable cells outside this matrix's scope.
    Untick(Selection),
    /// Use a Cartesian product, preserving all decisions on existing configurations.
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
    fn apply(&self, def: &mut Definition, required: bool) -> Result<MatrixEdit> {
        let matrix = def
            .matrices
            .iter_mut()
            .find(|m| m.key == self.edit.key)
            .context("Unknown Spec Matrix in this revision")?;
        let mut filters = Filters::new();
        for (dim, value) in &self.when {
            ensure!(
                matrix.dimensions.contains(dim),
                "Unknown parameter '{dim}' in this matrix"
            );
            ensure!(
                matrix.product.is_some()
                    || matrix
                        .variants
                        .iter()
                        .any(|row| row.config.get(dim) == Some(value)),
                "No configuration has that value for '{dim}'"
            );
            filters.entry(dim.clone()).or_default().push(value.clone());
        }
        if matrix.product.is_some() {
            let columns = if self.all_columns {
                matrix.columns.clone()
            } else {
                self.columns.clone()
            };
            return set_product_requirements(def, &self.edit.key, &filters, &columns, required)
                .map_err(anyhow::Error::msg);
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
        let handpicked = find(&definition, &self.key)?.product.is_none();
        let (cells, added) = change(&mut definition)?;
        let generated = handpicked && find(&definition, &self.key)?.product.is_some();
        let save = !self.dry_run && (generated || cells.changed > 0);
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

fn summary(def: &Definition, matrix: &SpecMatrix) -> Result<Value> {
    let totals = matrix.totals(def).map_err(anyhow::Error::msg)?;
    Ok(json!({
        "key": matrix.key, "name": matrix.name, "description": matrix.description,
        "dimensions": matrix.dimensions, "columns": matrix.columns.len(),
        "variants": totals.rows, "required": totals.required, "off": totals.off,
        "not_applicable": totals.not_applicable, "undecided": totals.undecided,
        "product": matrix.product.is_some(),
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
            Some(Command::Diff {
                from,
                to,
                offset,
                limit,
            }) => {
                ensure!(from < to, "Choose two increasing revisions of this Target");
                let before = client.revision(target, from).await?;
                let after = client.revision(target, to).await?;
                let changes = matrix_changes(&before, &after);
                ensure!(
                    offset <= changes.len(),
                    "Change offset exceeds the number of changes"
                );
                // An inherited expectation may be large and repeated on many
                // changed cells. Keep an entire change intact at a page edge.
                let mut remaining = 4 * 1024 * 1024usize;
                let mut count = 0;
                for change in changes.iter().skip(offset).take(limit as usize) {
                    let cost = serde_json::to_vec(change)?.len() + 1;
                    if cost > remaining && count > 0 {
                        break;
                    }
                    count += 1;
                    remaining = remaining.saturating_sub(cost);
                }
                let end = offset + count;
                emit(&json!({
                    "target":target,"from_revision":from,"revision":to,"offset":offset,
                    "total":changes.len(),"next_offset":(end<changes.len()).then_some(end),
                    "changes":&changes[offset..end],
                }))
            }
            None => {
                let detail = client.target(target).await?;
                let tables = detail
                    .definition
                    .matrices
                    .iter()
                    .map(|m| summary(&detail.definition, m))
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
            Some(Command::Page {
                key,
                revision,
                offset,
                limit,
                when,
                columns,
            }) => {
                let mut filters = Filters::new();
                for (key, value) in when {
                    filters.entry(key).or_default().push(value);
                }
                let page = client
                    .matrix_page(
                        target,
                        &MatrixPageRequest {
                            matrix: key,
                            revision,
                            offset,
                            limit,
                            when: filters,
                            columns,
                            focus: None,
                        },
                    )
                    .await?;
                emit(&page)
            }
            Some(Command::Tick(selection) | Command::Untick(selection)) => {
                selection
                    .edit
                    .apply(client, target, |def| {
                        Ok((selection.apply(def, required)?, 0))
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
                        generate_product(def, &edit.key, default).map_err(anyhow::Error::msg)?;
                    let changed = if default.is_some() {
                        added
                            .checked_mul(find(def, &edit.key)?.columns.len())
                            .context("Too many cells")?
                    } else {
                        0
                    };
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
