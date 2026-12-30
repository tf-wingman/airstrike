use super::{widgets::*, *};
use crate::inputs::{filters, multiple, number, select};
use std::collections::BTreeMap;

mod slices;
pub(super) use slices::slice_label;

#[derive(Default)]
pub(super) struct Launch {
    pub scope: LaunchScope,
    pub plan: Option<Arc<Plan>>,
}

impl Session {
    pub(super) fn plan(&mut self, scope: LaunchScope) {
        self.edit_scope(scope);
        self.preview();
    }

    pub(super) fn edit_scope(&mut self, scope: LaunchScope) {
        self.net.cancel(Slot::Preview);
        self.work.launch = Launch { scope, plan: None };
        self.navigate(Page::Plan);
    }

    fn preview(&mut self) {
        let Some(id) = self.selected else { return };
        let input = self.work.launch.scope.clone();
        self.work.launch.plan = None;
        self.error = None;
        if self.net.write_key().is_some()
            || self
                .work
                .detail
                .as_ref()
                .is_some_and(|current| slices::denial(&input, &current.definition).is_some())
        {
            return;
        }
        self.net.read(
            Slot::Preview,
            move |api| async move { api.preview(id, &input).await },
            |app, plan| {
                if Some(plan.target_id) == app.selected {
                    app.work.launch.plan = Some(Arc::new(plan));
                }
            },
        );
    }

    pub(super) fn launch_page(&mut self, ui: &mut Ui, current: &TargetDetail) {
        ui.horizontal_wrapped(|ui| {
            title(ui, Page::Plan.title());
            ui.weak(details([
                current.target.name.as_str(),
                &current.target.source_revision,
            ]));
        });
        ui.weak("Preview the intersection of your selections before accepting a frozen plan.");
        let d = &current.definition;
        let scope = &mut self.work.launch.scope;
        let prior = scope.clone();
        ui.columns(2, |columns| {
            select(
                &mut columns[0],
                "Campaign",
                &mut scope.campaign,
                d.campaigns
                    .iter()
                    .filter(|c| !c.retired)
                    .map(|c| c.key.as_str()),
                "Entire Target",
            );
            select(
                &mut columns[1],
                "Test Host",
                &mut scope.host,
                d.hosts
                    .iter()
                    .filter(|h| !h.disabled && h.test)
                    .map(|h| h.key.as_str()),
                "Any eligible Host",
            );
        });
        ui.horizontal_wrapped(|ui| {
            let policy = scope
                .policy
                .map_or("Inherit policy".to_owned(), |p| p.to_string());
            ui.label("Coverage");
            egui::ComboBox::from_id_salt("coverage")
                .selected_text(policy)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut scope.policy, None, "Inherit policy");
                    for &p in Coverage::ALL {
                        ui.selectable_value(&mut scope.policy, Some(p), p.to_string());
                    }
                });
            number(ui, "Selection seed", &mut scope.seed, 0);
        });
        if !scope.cases.is_empty() {
            ui.label(format!("Test cases    {}", scope.cases.join(", ")));
        }
        if !scope.behaviors.is_empty() {
            ui.label(format!(
                "Expected behaviors    {}",
                scope.behaviors.join(", ")
            ));
        }
        ui.collapsing(
            "Restrict test cases, expected behaviors or configurations",
            |ui| {
                multiple(
                    ui,
                    "Test cases",
                    &mut scope.cases,
                    d.cases.iter().map(|c| c.key.as_str()),
                );
                multiple(
                    ui,
                    "Expected behaviors",
                    &mut scope.behaviors,
                    d.behaviors.iter().map(|b| b.key.as_str()),
                );
                filters(ui, &mut scope.when, &d.dimensions);
                if scope.slice.is_none() && ui.button("Choose one configuration slice").clicked() {
                    scope.slice = Some(ConfigurationSlice {
                        number: 1,
                        rows: 64,
                    });
                }
            },
        );
        slices::controls(ui, scope);
        let invalid = slices::denial(scope, d);
        if let Some(reason) = invalid {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
        if *scope != prior {
            self.net.cancel(Slot::Preview);
            self.work.launch.plan = None;
        }
        let plan = self.work.launch.plan.clone();
        let busy = self.net.busy(Slot::Preview);
        let pending = self
            .net
            .write_key()
            .map(|_| "Wait for the pending command.");
        ui.horizontal_wrapped(|ui| {
            if action(
                ui,
                "Preview plan",
                invalid
                    .or(pending)
                    .or(busy.then_some("Computing the selected work.")),
            ) {
                self.preview();
            }
            if busy {
                ui.spinner();
            }
            if action(ui, "Clear selections", pending) {
                self.plan(LaunchScope::default());
            }
            if let Some(plan) = &plan {
                let reason = self
                    .denial(false)
                    .or_else(|| launch_blocker(plan, current, &self.work.launch.scope));
                if call(ui, "Start run", reason) {
                    let id = current.target.id;
                    let body = StartRun {
                        scope: self.work.launch.scope.clone(),
                        digest: plan.digest.clone(),
                    };
                    self.net.submit(
                        move |client| async move { client.start_run(id, &body).await },
                        |app, run| {
                            app.work.launch.plan = None;
                            app.accept_run(run, None);
                        },
                    );
                }
            }
        });
        if let Some(plan) = plan {
            if let Some(reason) = launch_blocker(&plan, current, &self.work.launch.scope) {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
            plan_details(ui, &plan);
        }
    }
}

pub(super) fn slice_identity(scope: &LaunchScope) -> Option<String> {
    scope
        .slice
        .as_ref()
        .map(|slice| format!("Slice {}   ·   {} rows per slice", slice.number, slice.rows))
}

fn launch_blocker(
    plan: &Plan,
    current: &TargetDetail,
    selection: &LaunchScope,
) -> Option<&'static str> {
    if plan.target_id != current.target.id || plan.revision != current.target.revision {
        return Some("The Target changed. Preview the current revision to continue.");
    }
    if let Some(reason) = slices::denial(selection, &current.definition) {
        return Some(reason);
    }
    if !slices::matches_selection(plan, selection) {
        return Some(
            "The preview does not match the requested configuration slice. Check the server version and preview again.",
        );
    }
    if plan.truncated {
        return Some("The plan is truncated. Narrow the selection before launching.");
    }
    if plan.assignments.is_empty() {
        return Some("No jobs match. Check test case coverage, filters and campaign restrictions.");
    }
    None
}

pub(super) fn configuration(labels: &Labels) -> String {
    if labels.is_empty() {
        return "Default".to_owned();
    }
    labels
        .iter()
        .map(|(key, val)| format!("{key}={val}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn plan_details(ui: &mut Ui, plan: &Plan) {
    section(ui, "Resolved plan");
    slice_label(ui, plan);
    ui.label(details([
        format!("Revision {}", plan.revision).as_str(),
        &plan.source,
        &plan.source_revision,
    ]));
    ui.monospace(format!("{}   {}", plan.compiler, plan.digest));
    ui.horizontal_wrapped(|ui| {
        ui.strong(quantity(plan.assignments.len(), "job"));
        let mut counts = BTreeMap::new();
        for o in &plan.obligations {
            *counts.entry(o.disposition).or_insert(0) += 1;
        }
        for (status, count) in counts {
            ui.label(format!("{count} {}", status.to_string().replace('_', " ")));
        }
    });
    for message in &plan.warnings {
        ui.colored_label(ui.visuals().warn_fg_color, display_text(message));
    }
    if plan.truncated {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Partial plan. Counts cover the returned selections.",
        );
    }
    if !plan.scope.host.is_empty() {
        ui.strong(format!("Pinned test Host   {}", plan.scope.host));
    }
    let omissions = plan
        .obligations
        .iter()
        .filter(|o| o.disposition != Disposition::Selected)
        .collect::<Vec<_>>();
    if !omissions.is_empty() {
        ui.collapsing(
            format!("Exclusions and other omissions   {}", omissions.len()),
            |ui| {
                for obligation in omissions {
                    ui.label(format!(
                        "{}  /  {}  ·  {}  ·  {}  {}",
                        obligation.action,
                        obligation.behavior,
                        configuration(&obligation.config),
                        obligation.disposition,
                        display_text(obligation.display_reason())
                    ));
                }
            },
        );
    }
    for (i, job) in plan.assignments.iter().enumerate() {
        ui.push_id(&job.key, |ui| {
            let case = plan.definition.cases.iter().find(|c| c.key == job.case);
            let hosts = if job.hosts.is_empty() {
                "No eligible Host".into()
            } else {
                job.hosts.join(", ")
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{}. {}", i + 1, job.case));
                ui.weak(configuration(&job.config));
                ui.label(format!("Test   {hosts}"));
                if !job.build_hosts.is_empty() {
                    ui.label(format!("Build   {}", job.build_hosts.join(", ")));
                }
            });
            if !job.blocked.is_empty() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Blocked   {}", job.blocked),
                );
            }
            if let Some(case) = case {
                for step in &case.steps {
                    if let Task::Agent {
                        agent, rationale, ..
                    } = &step.task
                    {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("Agent driver   {agent}   ·   {rationale}"),
                        );
                    }
                }
                for check in &job.checks {
                    if let Some(b) = plan
                        .definition
                        .behaviors
                        .iter()
                        .find(|b| b.key == check.behavior && !b.check.judge.is_empty())
                    {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("Judge   {}   ·   {}", b.check.judge, b.name),
                        );
                    }
                }
            }
            ui.collapsing(
                format!(
                    "{}   ·   {}   ·   Requirements and placement",
                    quantity(job.checks.len(), "assertion"),
                    quantity(job.trials as usize, "trial")
                ),
                |ui| {
                    if !job.requires.is_empty() {
                        ui.label(format!("Prerequisites    {}", job.requires.join(", ")));
                    }
                    for reason in job.display_reasons() {
                        ui.label(display_text(&reason));
                    }
                    if let Some(case) = case {
                        ui.label(format!("Minimum passes    {}", job.min_pass));
                        if !case.claims.is_empty() {
                            ui.label(format!("Resource demand    {:?}", case.claims));
                        }
                        for step in &case.steps {
                            ui.label(format!("{}    timeout {} ms", step.key, step.timeout_ms));
                            if let Task::Command { command } = &step.task {
                                ui.label(format!("Command grant    {command}"));
                            }
                            if matches!(step.task, Task::Script { .. }) {
                                ui.label("Sandbox required");
                            }
                        }
                    }
                    json(ui, job);
                },
            );
            ui.separator();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planner_shows_assertions_and_expected_behaviors_without_rewriting_frozen_reasons() {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "obligations":[{"disposition":"unspecified", "reason":"No behavior declared for this action"}],
            "assignments":[{"key":"job", "trials":1, "checks":[{}], "reasons":["Additional checks for step dependencies (1)"]}]
        })).unwrap();
        let before = serde_json::to_value(&plan).unwrap();
        for label in [
            "Exclusions and other omissions   1",
            "1 assertion   ·   1 trial   ·   Requirements and placement",
        ] {
            testing::click(&ctx, label, |ui| plan_details(ui, &plan));
        }
        let mut frame = ctx.run_ui(Default::default(), |ui| plan_details(ui, &plan));
        frame.textures_delta.clear();
        for label in [
            "No expected behavior declared for this operation",
            "Additional assertions for step dependencies (1)",
        ] {
            assert!(
                frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text().contains(label)
                )),
                "Missing {label}"
            );
        }
        assert_eq!(serde_json::to_value(&plan).unwrap(), before);
    }

    #[test]
    fn only_complete_nonempty_current_plans_can_be_submitted() {
        let current = TargetDetail::default();
        let selection = LaunchScope::default();
        let mut plan = Plan::default();
        assert!(launch_blocker(&plan, &current, &selection).is_some());
        plan.assignments.push(Assignment::default());
        assert_eq!(launch_blocker(&plan, &current, &selection), None);
        plan.truncated = true;
        assert!(launch_blocker(&plan, &current, &selection).is_some());
        plan.truncated = false;
        plan.revision += 1;
        assert!(launch_blocker(&plan, &current, &selection).is_some());
    }
}
