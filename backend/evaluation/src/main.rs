//! Offline developer check. Never use scores or private references as planner inputs.
use airstrike_planner::{Obligation, Plan, select};
use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

mod references;
use references::References;

const USAGE: &str = "airstrike-evaluation PLAN_A PLAN_B PLAN_C [REFERENCES]";

fn main() -> Result<()> {
    let paths: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!((3..=4).contains(&paths.len()), USAGE);
    let plans = [read(&paths[0])?, read(&paths[1])?, read(&paths[2])?];
    let references = paths.get(3).map(read).transpose()?;
    let report = compare(&plans, references)?;
    serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
    println!();
    Ok(())
}

fn read<T: DeserializeOwned>(path: impl AsRef<Path>) -> Result<T> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let path = path.as_ref();
    ensure!(path.is_file(), "{} must be a file", path.display());
    let mut bytes = vec![];
    std::fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "{} exceeds 16 MiB",
        path.display()
    );
    serde_json::from_slice(&bytes).with_context(|| format!("Cannot read {}", path.display()))
}

struct Index<'a> {
    plan: &'a Plan,
    rows: BTreeMap<&'a str, &'a Obligation>,
    selected: BTreeSet<&'a str>,
    operations: BTreeMap<&'a str, BTreeSet<(&'a str, &'a str)>>,
}

impl<'a> Index<'a> {
    fn new(plan: &'a Plan) -> Result<Self> {
        ensure!(plan.schema_version == 1, "Unsupported plan schema");
        let rows: BTreeMap<_, _> = plan
            .obligations
            .iter()
            .map(|o| (o.id.as_str(), o))
            .collect();
        ensure!(rows.len() == plan.obligations.len(), "Duplicate obligation");
        for row in rows.values() {
            ensure!(row.id == row.identity(), "Identity mismatch for {}", row.id);
        }
        let selected = checked_ids(&plan.selected, &rows, |o| o.selected)?;
        checked_ids(&plan.required_obligations, &rows, |o| o.required)?;
        let mut operations = BTreeMap::new();
        for id in &selected {
            let row = rows[id];
            if !row.operation_id.trim().is_empty() {
                operations
                    .entry(row.operation_id.as_str())
                    .or_insert_with(BTreeSet::new)
                    .insert((row.method.as_str(), row.implementation.as_str()));
            }
        }
        Ok(Self {
            plan,
            rows,
            selected,
            operations,
        })
    }

    fn summary(&self) -> Value {
        let p = self.plan;
        // The saved plan already contains reconciled proposals. Replay only selection.
        let replay = || {
            let mut replayed = select(
                &p.source_revision,
                &p.test_revision,
                p.budget.max_cases,
                p.budget.runner_secs,
                p.obligations.clone(),
                p.gaps.clone(),
            );
            replayed.inputs_sha256.clone_from(&p.inputs_sha256);
            replayed
        };
        let first = replay();
        let mut methods = BTreeMap::<&str, usize>::new();
        for id in &self.selected {
            *methods.entry(&self.rows[id].method).or_default() += 1;
        }
        let missing: Vec<_> = self
            .rows
            .values()
            .filter(|o| o.required && !o.selected)
            .map(|o| json!({"id":o.id, "operation":o.operation_id, "reason":o.selection_reason}))
            .collect();
        json!({
            "source_revision":p.source_revision, "test_revision":p.test_revision,
            "inputs_sha256":p.inputs_sha256,
            "catalog_version":p.catalog_version, "budget":p.budget,
            "obligations":self.rows.len(), "selected":self.selected.len(),
            "selected_operations": self.operations.len(),
            "required":p.required_obligations.len(), "missing_required":missing,
            "gap_count":p.gaps.len(), "selected_methods":methods,
            "replay":{"two_attempts_equal":first==replay(),"matches_saved_plan":&first==p}
        })
    }
}

fn checked_ids<'a>(
    ids: &'a [String],
    rows: &BTreeMap<&str, &Obligation>,
    flag: fn(&Obligation) -> bool,
) -> Result<BTreeSet<&'a str>> {
    let index: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    ensure!(
        ids.len() == index.len()
            && index
                == rows
                    .iter()
                    .filter_map(|(&id, row)| flag(row).then_some(id))
                    .collect(),
        "Selected or required IDs disagree with the recorded obligations"
    );
    Ok(index)
}

fn pair(a: &Index<'_>, b: &Index<'_>) -> (Option<f64>, Value) {
    let common = a.selected.intersection(&b.selected).count();
    let union = a.selected.len() + b.selected.len() - common;
    let score = (union > 0).then(|| common as f64 / union as f64);
    // Compare the methods chosen for the same operation even if the actors,
    // variants or observation wording led to different obligation IDs.
    let mut operation_common = 0;
    let mut operation_methods = vec![];
    for (id, left) in &a.operations {
        let Some(right) = b.operations.get(id) else {
            continue;
        };
        operation_common += 1;
        if left != right {
            operation_methods.push(json!({"operation_id":id, "left":left, "right":right}));
        }
    }
    let operation_union = a.operations.len() + b.operations.len() - operation_common;
    let operation_score =
        (operation_union > 0).then(|| operation_common as f64 / operation_union as f64);
    // Compare every shared proposal. A disagreement can itself prevent selection.
    let mut effects = vec![];
    let mut methods = vec![];
    let mut boundaries = vec![];
    for (id, l) in &a.rows {
        let Some(r) = b.rows.get(id) else { continue };
        if l.expected != r.expected || l.prohibited != r.prohibited {
            effects.push(json!({"id":id,"expected":[l.expected,r.expected],"prohibited":[l.prohibited,r.prohibited]}));
        }
        if l.method != r.method || l.implementation != r.implementation {
            methods.push(json!({"id":id, "method":[l.method,r.method],"implementation":[l.implementation,r.implementation]}));
        }
        if l.boundary != r.boundary {
            boundaries.push(json!({"id":id, "boundary":[l.boundary,r.boundary]}));
        }
    }
    let (l, r) = (&a.plan.budget, &b.plan.budget);
    (
        score,
        json!({
            "selected_overlap":score, "common":common, "union":union,
            "selected_operation_overlap":operation_score, "operation_common":operation_common,
            "operation_union":operation_union, "operation_method_changes":operation_methods,
            "only_left":a.selected.difference(&b.selected).collect::<Vec<_>>(),
            "only_right":b.selected.difference(&a.selected).collect::<Vec<_>>(),
            "effect_changes":effects,"method_changes":methods,"boundary_changes":boundaries,
            "same_limits":l.max_cases==r.max_cases && l.runner_secs==r.runner_secs,
            "same_inputs":a.plan.inputs_sha256.as_ref().zip(b.plan.inputs_sha256.as_ref()).map(|(a,b)| a==b),
            "same_source_revision":a.plan.source_revision==b.plan.source_revision,
            "same_test_revision":a.plan.test_revision==b.plan.test_revision,
            "same_catalog":a.plan.catalog_version==b.plan.catalog_version
        }),
    )
}

fn compare([a, b, c]: &[Plan; 3], references: Option<References>) -> Result<Value> {
    let (a, b, c) = (Index::new(a)?, Index::new(b)?, Index::new(c)?);
    let mut pairs = BTreeMap::new();
    let mut lowest: Option<f64> = None;
    for (name, l, r) in [("AB", &a, &b), ("AC", &a, &c), ("BC", &b, &c)] {
        let (score, report) = pair(l, r);
        if let Some(score) = score {
            lowest = Some(lowest.unwrap_or(score).min(score));
        }
        pairs.insert(name, report);
    }
    Ok(json!({
        "interpretation":"ID overlap measures selection stability only. A shared operation can have different obligations. Inspect effects, inputs and actual assertions before judging correctness.",
        "plans":{"A":a.summary(),"B":b.summary(),"C":c.summary()},
        "pairs":pairs, "lowest_selected_overlap":lowest,
        "references":references.map(|r| r.score([&a,&b,&c])).transpose()?
    }))
}

#[cfg(test)]
mod tests;
