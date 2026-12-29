//! Compile versioned definitions into reproducible, scoped launch plans.

#[cfg(test)]
mod acceptance;
mod assignments;
mod capabilities;
mod configurations;
mod dependencies;
mod flow;
mod hosts;
mod identity;
mod inputs;
mod limits;
mod obligations;
mod pairwise;
mod parameters;
mod policy;
mod scope;
mod steps;
mod subset;

use airstrike_model::{Binding, Definition, Disposition, LaunchScope, Plan, TargetDetail};
use capabilities::Grants;
pub use capabilities::check_binding;
use configurations::Configurations;
pub use flow::{
    MAX_STEP_INPUT_BYTES, MAX_STEP_OUTPUT_BYTES, expand, expand_step, step_inputs, validate_outputs,
};
use hosts::Inventory;
pub use identity::plan_digest;
pub use limits::{
    MAX_ASSIGNMENTS, MAX_OBLIGATIONS, MAX_TRIAL_CHECKS, MAX_TRIALS, MAX_TRIALS_PER_ASSIGNMENT,
    check_limits,
};
use obligations::Matrix;
use pairwise::pairwise;
pub use parameters::expand_text;
use policy::CoverageSelection;
use scope::{Selection, resolve_scope};
pub use steps::active_steps;
pub use subset::subset;

/// Pin the compilation rules, evidence evaluator and immutable Programs.
pub fn compiler() -> String {
    format!(
        "airstrike-planner/v8+{}@{}",
        crate::evaluator::VERSION,
        crate::programs::catalog_digest()
    )
}

/// Older plans pin only the compiler and Program catalog. Newer fingerprints
/// include the exact evaluator release between the two.
pub fn pinned_evaluator(compiler: &str) -> Option<&str> {
    let (_, suffix) = compiler
        .strip_prefix("airstrike-planner/")?
        .split_once('+')?;
    let (version, _) = suffix.split_once('@')?;
    Some(version)
}

/// Offline preview using the declared inventory without operator grant data.
pub fn compile(detail: &TargetDetail, scope: &LaunchScope) -> Result<Plan, String> {
    compile_using(detail, scope, Grants::default())
}

/// Compile against the operator bindings granted to this Target. An empty
/// list permits no placements. Only eligible Host keys enter the frozen plan.
pub fn compile_with_bindings(
    detail: &TargetDetail,
    scope: &LaunchScope,
    bindings: &[Binding],
) -> Result<Plan, String> {
    compile_using(detail, scope, Grants::new(bindings)?)
}

/// The original snapshot stays immutable while an ordered copy drives
/// selection, placement and hashing.
fn compile_using(
    detail: &TargetDetail,
    scope: &LaunchScope,
    grants: Grants<'_>,
) -> Result<Plan, String> {
    crate::validation::validate(&detail.definition)?;
    let mut def = detail.definition.clone();
    identity::normalize(&mut def);
    let mut scope = scope.clone();
    identity::normalize_scope(&mut scope);
    let selection = resolve_scope(&def, &scope)?;
    let inventory = Inventory::new(&def, &scope.host, grants);
    let matrix = Matrix::declarations(&def, &selection)?;
    let can_narrow = !matrix.narrowed
        && def.dimensions.iter().any(|d| {
            selection
                .when
                .get(&d.key)
                .is_some_and(|v| v.len() < d.values.len())
        });
    let mut plan = materialize(detail, &def, &scope, &selection, &inventory, matrix)?;
    if plan.truncated && can_narrow {
        // Wide labels or numerous checks can exhaust the serialized size
        // budget even when row counts fit. Retry only the exact requested
        // configurations, retaining the original boundary and placement rules.
        drop(plan);
        let mut dimensions = def.dimensions.clone();
        for d in &mut dimensions {
            if let Some(values) = selection.when.get(&d.key) {
                d.values.clone_from(values);
            }
        }
        let mut slice = Matrix::from_dimensions(&def, &selection, &dimensions)?;
        slice.narrowed = true;
        plan = materialize(detail, &def, &scope, &selection, &inventory, slice)?;
    }
    if plan.truncated {
        // Return complete rows and a clear reason even for oversized previews.
        while check_limits(&plan).is_err() && !plan.obligations.is_empty() {
            let mut end = plan.obligations.len() / 2;
            while end > 0 && plan.obligations[end - 1].config == plan.obligations[end].config {
                end -= 1;
            }
            plan.obligations.truncate(end);
        }
        check_limits(&plan)?;
    } else {
        inputs::validate(&plan)?;
    }
    plan.digest = plan_digest(&plan);
    Ok(plan)
}

fn materialize(
    detail: &TargetDetail,
    def: &Definition,
    scope: &LaunchScope,
    selection: &Selection,
    inventory: &Inventory<'_>,
    mut matrix: Matrix,
) -> Result<Plan, String> {
    let mut requested = matrix.select(def, scope, selection);
    requested.include_prerequisites(def, &matrix)?;
    let assignments = if matrix.truncated || requested.truncated {
        Vec::new()
    } else {
        matrix.bind(def, &requested, inventory, selection.policy)?
    };
    let mut plan = Plan {
        target_id: detail.target.id,
        revision: detail.target.revision,
        source: detail.target.source.clone(),
        source_revision: detail.target.source_revision.clone(),
        definition: detail.definition.clone(),
        compiler: compiler(),
        scope: scope.clone(),
        assignments,
        obligations: matrix.obligations,
        configuration_range: matrix.range,
        // Reserve the serialized space before verifying the size limit.
        digest: "0".repeat(64),
        ..Plan::default()
    };
    if let (Some(request), Some(range)) = (&scope.slice, &plan.configuration_range) {
        plan.warnings.push(format!(
            "Configuration slice {} of {} covers rows {}–{} of {} before exclusions. Counts apply to this slice only.",
            request.number, range.slices, range.first, range.last, range.total
        ));
    } else if matrix.narrowed {
        plan.warnings.push("Coverage totals include the selected configuration slice only. Global totals are unknown".into());
    }
    if matrix.truncated || requested.truncated {
        truncate(
            &mut plan,
            "The matrix exceeds the preview limits. Narrow the configuration or case selection",
        );
    } else if let Err(reason) = check_limits(&plan) {
        truncate(&mut plan, &reason);
    }
    Ok(plan)
}

fn truncate(plan: &mut Plan, reason: &str) {
    plan.truncated = true;
    plan.warnings.push(reason.into());
    plan.assignments.clear();
    for cell in &mut plan.obligations {
        if matches!(
            cell.disposition,
            Disposition::Selected | Disposition::Missing
        ) {
            cell.disposition = Disposition::Unselected;
            cell.reason = "Incomplete preview".into();
            cell.checks.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_target_has_a_reproducible_preview_and_no_work() {
        let detail = TargetDetail::default();
        let plan = compile(&detail, &LaunchScope::default()).unwrap();
        assert!(plan.assignments.is_empty() && plan.obligations.is_empty());
        assert_eq!(
            pinned_evaluator(&plan.compiler),
            Some(crate::evaluator::VERSION)
        );
        assert_eq!(pinned_evaluator("airstrike-planner/v1@catalog"), None);
        assert!(plan.compiler.ends_with(&crate::programs::catalog_digest()));
        assert_eq!(plan.digest, plan_digest(&plan));
        assert_eq!(plan, compile(&detail, &LaunchScope::default()).unwrap());
    }

    #[test]
    fn unknown_selectors_reject_the_entire_launch() {
        let scope = LaunchScope {
            cases: vec!["foreign".into()],
            ..LaunchScope::default()
        };
        assert!(compile(&TargetDetail::default(), &scope).is_err());
    }
}
