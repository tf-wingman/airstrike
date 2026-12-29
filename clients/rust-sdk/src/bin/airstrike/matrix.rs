use super::emit;
use airstrike_sdk::{Client, SpecGrid, model::*};
use anyhow::{Context, Result};
use clap::{Args, Subcommand};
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
        }
    }
}
