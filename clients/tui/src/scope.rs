//! Manual previews bind a single requested selection to its server response.

use airstrike_model::{ConfigurationSlice, Coverage, Definition, LaunchScope, Plan};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

const MAX_ROWS: u32 = 16_384;

/// A blank number with a nonempty row size is ambiguous. Reject it instead
/// of broadening the edited scope to every matching configuration.
pub fn from_form(mut value: Value) -> Result<LaunchScope> {
    let fields = value
        .as_object_mut()
        .and_then(|record| record.remove("slice"))
        .context("Missing slice fields")?;
    let number = fields["number"]
        .as_str()
        .context("Missing slice number")?
        .trim();
    let rows = fields["rows"]
        .as_str()
        .context("Missing slice size")?
        .trim();
    let mut scope: LaunchScope = serde_json::from_value(value)?;
    if number.is_empty() {
        ensure!(
            rows.is_empty(),
            "Enter a slice number or clear both slice fields."
        );
    } else {
        let number = number
            .parse::<u32>()
            .ok()
            .filter(|&n| n > 0)
            .context("Slice number must be 1–4294967295.")?;
        let rows = if rows.is_empty() {
            64
        } else {
            rows.parse::<u32>()
                .ok()
                .filter(|n| (1..=MAX_ROWS).contains(n))
                .context("Rows per slice must be 1–16384.")?
        };
        scope.slice = Some(ConfigurationSlice { number, rows });
    }
    Ok(scope)
}

pub fn compatible(request: &LaunchScope, definition: &Definition) -> Result<(), &'static str> {
    let coverage = request.policy.or_else(|| {
        definition
            .campaigns
            .iter()
            .find(|campaign| campaign.key == request.campaign)
            .map(|campaign| campaign.policy)
    });
    if request.slice.is_some() && coverage == Some(Coverage::Pairwise) {
        return Err(
            "Pairwise needs the full grid. Clear both slice fields or choose another coverage policy.",
        );
    }
    Ok(())
}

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
        (Some(slice), Some(range)) if slice.number != 0 && (1..=MAX_ROWS).contains(&slice.rows) => {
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
