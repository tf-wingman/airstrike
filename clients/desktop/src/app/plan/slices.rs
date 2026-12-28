//! A slice is a page in the server's filtered configuration grid. Exclusions
//! and applicability checks can reduce the number of runnable assignments.
use super::*;

const MAX_ROWS: u32 = 16_384;
const ORDER: &str =
    "Rows follow Campaign, Host and dimension filters, before exclusions and applicability checks.";

pub(super) fn controls(ui: &mut Ui, scope: &mut LaunchScope) {
    let Some(slice) = scope.slice.as_mut() else {
        return;
    };
    let remove = ui
        .horizontal_wrapped(|ui| {
            number(ui, "Slice number", &mut slice.number, 1);
            let label = ui.label("Rows per slice");
            ui.add(egui::DragValue::new(&mut slice.rows).range(1..=MAX_ROWS))
                .labelled_by(label.id);
            ui.button("Remove slice").clicked()
        })
        .inner;
    if remove {
        scope.slice = None;
    } else {
        ui.weak(format!("Start at slice 1. Choose 1–16,384 rows. {ORDER}"));
    }
}

pub(super) fn denial(scope: &LaunchScope, definition: &Definition) -> Option<&'static str> {
    let slice = scope.slice.as_ref()?;
    if slice.number == 0 || !(1..=MAX_ROWS).contains(&slice.rows) {
        return Some("Slice numbers start at 1. Choose 1–16,384 configuration rows.");
    }
    let policy = scope.policy.or_else(|| {
        definition
            .campaigns
            .iter()
            .find(|campaign| !scope.campaign.is_empty() && campaign.key == scope.campaign)
            .map(|campaign| campaign.policy)
    });
    (policy == Some(Coverage::Pairwise)).then_some(
        "Pairwise coverage requires the full grid. Remove the slice or choose another coverage policy."
    )
}

// Reject a server that dropped the slice or returned an inconsistent range.
// A sliced request must never be promoted to a full-grid launch.
pub(super) fn matches_selection(plan: &Plan, scope: &LaunchScope) -> bool {
    if plan.scope.slice != scope.slice {
        return false;
    }
    match (&scope.slice, &plan.configuration_range) {
        (None, None) => true,
        (Some(slice), Some(range)) if slice.number > 0 && (1..=MAX_ROWS).contains(&slice.rows) => {
            let size = u64::from(slice.rows);
            let first = u64::from(slice.number - 1) * size + 1;
            first <= range.total
                && first == range.first
                && range.last == (first + size - 1).min(range.total)
                && u64::from(range.slices) == range.total.div_ceil(size)
        }
        _ => false,
    }
}

pub(in crate::app) fn slice_label(ui: &mut Ui, plan: &Plan) {
    let Some(slice) = &plan.scope.slice else {
        return;
    };
    if let Some(range) = &plan.configuration_range {
        ui.strong(format!(
            "Slice {} of {}    •    Rows {}–{} of {}    •    {} rows per slice",
            slice.number, range.slices, range.first, range.last, range.total, slice.rows
        ))
        .on_hover_text(ORDER);
    } else {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Slice {}    •    Row range unavailable", slice.number),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(number: u32, rows: u32) -> LaunchScope {
        LaunchScope {
            slice: Some(ConfigurationSlice { number, rows }),
            ..Default::default()
        }
    }

    #[test]
    fn planning_another_slice_keeps_all_filters_and_waits_for_an_explicit_preview() {
        let scope = LaunchScope {
            host: "builder".into(),
            campaign: "smoke".into(),
            cases: vec!["login".into()],
            behaviors: vec!["redirect".into()],
            when: [("browser".into(), vec!["webkit".into()])].into(),
            policy: Some(Coverage::Exhaustive),
            seed: 7,
            ..request(4, 64)
        };
        let client = Client::new("http://127.0.0.1:0", "test-only-token").unwrap();
        let mut app = Session::new(
            Network::new(&Context::default(), client),
            Theme::MaterialLight,
        );
        app.selected = Some(Uuid::new_v4());
        app.work.launch.plan = Some(Arc::new(Plan::default()));
        app.edit_scope(scope.clone());
        assert_eq!(app.work.page, Page::Plan);
        assert_eq!(app.work.launch.scope, scope);
        assert!(app.work.launch.plan.is_none());
        assert!(!app.net.busy(Slot::Preview));
        assert!(app.net.write_key().is_none());
        assert_eq!(
            slice_identity(&scope).unwrap(),
            "Slice 4   ·   64 rows per slice"
        );
        assert_eq!(slice_identity(&LaunchScope::default()), None);
    }

    #[test]
    fn limits_and_inherited_pairwise_policy_do_not_reset_the_requested_slice() {
        let definition = Definition {
            campaigns: vec![Campaign {
                key: "pairs".into(),
                policy: Coverage::Pairwise,
                ..Default::default()
            }],
            ..Default::default()
        };
        for invalid in [request(0, 1), request(1, 0), request(1, MAX_ROWS + 1)] {
            assert!(denial(&invalid, &definition).is_some());
        }
        let mut scope = request(u32::MAX, MAX_ROWS);
        assert_eq!(denial(&scope, &definition), None);
        scope.campaign = "pairs".into();
        assert!(denial(&scope, &definition).is_some());
        scope.policy = Some(Coverage::Exhaustive);
        assert_eq!(denial(&scope, &definition), None);
        scope.policy = Some(Coverage::Pairwise);
        assert!(denial(&scope, &definition).is_some());
        scope.slice = None;
        assert_eq!(denial(&scope, &definition), None);
    }

    #[test]
    fn a_short_final_slice_can_launch_but_a_missing_or_changed_slice_cannot() {
        let current = TargetDetail::default();
        let scope = request(3, 64);
        let mut plan = Plan {
            assignments: vec![Assignment::default()],
            ..Default::default()
        };
        assert!(launch_blocker(&plan, &current, &scope).is_some());
        plan.scope = scope.clone();
        assert!(launch_blocker(&plan, &current, &scope).is_some());
        plan.configuration_range = Some(ConfigurationRange {
            first: 129,
            last: 137,
            total: 137,
            slices: 3,
        });
        assert_eq!(launch_blocker(&plan, &current, &scope), None);
        for changed in [request(2, 64), request(3, 32), LaunchScope::default()] {
            assert!(launch_blocker(&plan, &current, &changed).is_some());
        }
        plan.configuration_range.as_mut().unwrap().last += 1;
        assert!(launch_blocker(&plan, &current, &scope).is_some());
    }
}
