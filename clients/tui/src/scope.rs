//! Manual previews bind a single requested selection to its server response.

use airstrike_model::{LaunchScope, Plan};

/// Run summaries carry the requested size. Only the full plan knows how
/// many rows the last slice contains and how many slices cover the grid.
pub fn requested(scope: &LaunchScope) -> Option<String> {
    scope
        .slice
        .as_ref()
        .map(|s| format!("Slice {} · {} rows per slice", s.number, s.rows))
}

pub fn label(plan: &Plan) -> Option<String> {
    let slice = plan.scope.slice.as_ref()?;
    if let Some(range) = &plan.configuration_range {
        Some(format!(
            "Slice {}/{} · rows {}–{} of {}",
            slice.number, range.slices, range.first, range.last, range.total
        ))
    } else {
        requested(&plan.scope)
    }
}

pub fn description(plan: &Plan) -> String {
    label(plan).map_or_else(String::new, |label| format!(
        "{label}\nFiltered configurations before exclusions and applicability checks. Counts cover this slice only.\n\n"
    ))
}

/// The planner can reorder set-like filters, but must never drop one or
/// silently exchange the requested slice for the full grid.
pub fn matches(requested: &LaunchScope, plan: &Plan) -> bool {
    fn ordered(scope: &LaunchScope) -> LaunchScope {
        let mut scope = scope.clone();
        scope.cases.sort_unstable();
        scope.behaviors.sort_unstable();
        for values in scope.when.values_mut() {
            values.sort_unstable();
        }
        scope
    }
    if ordered(requested) != ordered(&plan.scope) {
        return false;
    }
    match (&requested.slice, &plan.configuration_range) {
        (None, None) => true,
        (Some(slice), Some(range)) if slice.number != 0 && (1..=16384).contains(&slice.rows) => {
            let rows = u64::from(slice.rows);
            let end = u64::from(slice.number) * rows;
            range.first == end - rows + 1
                && range.last == end.min(range.total)
                && range.first <= range.last
                && u64::from(range.slices) == range.total.div_ceil(rows)
        }
        _ => false,
    }
}
