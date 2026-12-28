//! Manual previews bind a single requested selection to its server response.

use airstrike_model::{LaunchScope, Plan};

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
