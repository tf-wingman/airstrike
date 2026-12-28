//! Optional comparisons with human references. Nothing in this view changes
//! the frozen assessment, requests an Agent turn or starts a trial.
use super::*;
use std::collections::HashMap;

mod editor;

#[derive(Default)]
pub(super) struct HumanReview {
    snapshot: Option<Arc<Snapshot>>,
    history: Vec<JudgeReference>,
    draft: Option<ReferenceInput>,
    refresh_needed: bool,
}

pub(super) struct Snapshot {
    data: Calibration,
    by_trial: HashMap<Uuid, HashMap<String, usize>>,
}

fn reviewable(check: &CheckResult) -> bool {
    check.provisional
        && matches!(
            check.verdict,
            Verdict::Pass | Verdict::Fail | Verdict::Inconclusive
        )
        && check.attempt_id.is_some_and(|id| !id.is_nil())
        && !check.trial_id.is_nil()
        && !check.key.trim().is_empty()
}

fn available(run: &Run) -> bool {
    run.status.terminal()
        && !run.assessment.digest.is_empty()
        && run.assessment.checks.iter().any(reviewable)
}

fn matches_run(data: &Calibration, run: &Run) -> bool {
    run.status.terminal()
        && run.target_id == data.target_id
        && run.id == data.run_id
        && run.assessment.digest == data.assessment_digest
}

impl Snapshot {
    fn new(run: &Run, data: Calibration) -> Option<Self> {
        if !matches_run(&data, run) {
            return None;
        }
        let mut by_trial = HashMap::new();
        for (index, item) in data.references.iter().enumerate() {
            if item.target_id != data.target_id
                || item.run_id != data.run_id
                || item.assessment_digest != data.assessment_digest
                || by_trial
                    .entry(item.trial_id)
                    .or_insert_with(HashMap::new)
                    .insert(item.key.clone(), index)
                    .is_some()
            {
                return None;
            }
        }
        let snapshot = Self { data, by_trial };
        let matched = run
            .assessment
            .checks
            .iter()
            .filter(|check| reviewable(check) && snapshot.current(check).is_some())
            .count();
        (matched == snapshot.data.references.len()).then_some(snapshot)
    }

    fn current(&self, check: &CheckResult) -> Option<&JudgeReference> {
        let index = self.by_trial.get(&check.trial_id)?.get(&check.key)?;
        self.data
            .references
            .get(*index)
            .filter(|r| Some(r.attempt_id) == check.attempt_id)
    }
}

fn group_counts(ui: &mut Ui, group: &CalibrationGroup) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(&group.behavior);
        ui.label(format!(
            "{} of {} reviewed    •    {} agreed    •    {} false accepts    •    {} false rejects",
            group.reviewed,
            group.eligible,
            group.agreements,
            group.false_accepts,
            group.false_rejects
        ));
    });
    ui.weak(format!(
        "{}   •   {} / {} / {}   •   {} unavailable   •   {} Judge abstentions ({} with a decisive reference)",
        group.judge, group.provider, group.model, group.effort, group.unavailable, group.abstentions, group.reviewed_abstentions
    ));
    ui.weak(format!(
        "Human references    {} pass    {} fail    {} inconclusive",
        group.reference_pass, group.reference_fail, group.reference_inconclusive
    ))
    .on_hover_text(format!("Rubric digest    {}", group.rubric_digest));
}

fn decision(ui: &mut Ui, reference: &JudgeReference) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Human reference    {}", reference.verdict));
        ui.weak(format!(
            "{}    •    Reviewer {}",
            reference.created_at.format("%d %b %Y %H:%M UTC"),
            short(reference.reviewer_id)
        ))
        .on_hover_text(reference.reviewer_id.to_string());
    });
    ui.label(display_text(&reference.reason));
}

impl Session {
    pub(in crate::app) fn clear_judge_review(&mut self) {
        self.net.cancel(Slot::Calibration);
        self.net.cancel(Slot::ReferenceHistory);
        self.work.review.human = HumanReview::default();
    }

    fn load_calibration(&mut self, target: Uuid, id: Uuid) {
        self.net.cancel(Slot::ReferenceHistory);
        self.work.review.human.history.clear();
        self.net.read(
            Slot::Calibration,
            move |api| async move { api.calibration(target, id).await },
            move |app, data| {
                let Some(run) = &app.work.execution.run else {
                    return;
                };
                if run.id != id || run.target_id != target {
                    return;
                }
                let Some(snapshot) = Snapshot::new(run, data) else {
                    app.clear_judge_review();
                    app.error =
                        Some("The references do not match this assessment. Reload the run.".into());
                    return;
                };
                app.work.review.human.snapshot = Some(Arc::new(snapshot));
                app.work.review.human.refresh_needed = false;
            },
        );
    }

    pub(super) fn judge_review(&mut self, ui: &mut Ui, run: &Run) -> Option<Arc<Snapshot>> {
        if !available(run) {
            return None;
        }
        if self
            .work
            .review
            .human
            .snapshot
            .as_ref()
            .is_some_and(|s| !matches_run(&s.data, run))
        {
            self.clear_judge_review();
        }
        let open = self.work.review.human.snapshot.is_some();
        let pending = self
            .net
            .write_key()
            .map(|_| "Wait for the pending command.");
        ui.horizontal_wrapped(|ui| {
            if self.net.busy(Slot::Calibration) {
                ui.spinner();
                ui.weak("Loading human references…");
            } else if action(
                ui,
                if open {
                    "Refresh references"
                } else {
                    "Review Judge decisions"
                },
                pending,
            ) {
                self.load_calibration(run.target_id, run.id);
            }
            if let Some(draft) = &self.work.review.human.draft {
                ui.label(format!(
                    "Editing reference for trial {}",
                    short(draft.trial_id)
                ));
                if action(ui, "Discard draft", pending) {
                    self.work.review.human.draft = None;
                }
            } else if open && ui.button("Close review").clicked() {
                self.clear_judge_review();
            }
        });
        let snapshot = self.work.review.human.snapshot.clone()?;
        if self.work.review.human.refresh_needed
            && pending.is_none()
            && !self.net.busy(Slot::Calibration)
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Refresh references before recording another decision.",
            );
        }
        ui.weak("This sample compares provisional Judge decisions with human references. Inconclusive references are excluded from agreement and error counts. Official results remain unchanged. No model is called.");
        for group in &snapshot.data.groups {
            group_counts(ui, group);
        }
        Some(snapshot)
    }

    pub(super) fn human_reference(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        check: &CheckResult,
    ) {
        if !reviewable(check) {
            return;
        }
        ui.push_id(
            ("reference", &check.key, check.trial_id, check.attempt_id),
            |ui| {
                if let Some(reference) = snapshot.current(check) {
                    decision(ui, reference);
                    self.reference_history(ui, reference);
                } else {
                    ui.weak("No human reference yet.");
                }
                self.reference_form(ui, snapshot, check);
            },
        );
    }

    fn reference_history(&mut self, ui: &mut Ui, reference: &JudgeReference) {
        let records = &mut self.work.review.human.history;
        if records.first().is_some_and(|r| r.id == reference.id) {
            if ui.button("Hide reference history").clicked() {
                records.clear();
            } else {
                ui.weak("Latest 100 decisions at most, newest first.");
                ScrollArea::vertical()
                    .id_salt(reference.id)
                    .max_height(190.)
                    .show(ui, |ui| {
                        for item in records {
                            decision(ui, item);
                            ui.separator();
                        }
                    });
            }
        } else if action(
            ui,
            "Reference history",
            (self.net.busy(Slot::ReferenceHistory) || self.net.busy(Slot::Calibration))
                .then_some("Loading references."),
        ) {
            self.load_reference_history(reference.clone());
        }
    }

    fn load_reference_history(&mut self, reference: JudgeReference) {
        let previous = reference.clone();
        self.net.read(
            Slot::ReferenceHistory,
            move |api| async move {
                api.calibration_history(
                    previous.target_id,
                    previous.run_id,
                    &previous.key,
                    previous.trial_id,
                )
                .await
            },
            move |app, history| {
                if !valid_history(&reference, &history) {
                    app.work.review.human.refresh_needed = true;
                    app.error = Some(
                        "The reference history changed. Refresh references before reviewing."
                            .into(),
                    );
                    return;
                }
                app.work.review.human.history = history;
            },
        );
    }
}

fn valid_history(latest: &JudgeReference, history: &[JudgeReference]) -> bool {
    history.first() == Some(latest)
        && history.len() <= 100
        && history.iter().all(|item| {
            item.target_id == latest.target_id
                && item.run_id == latest.run_id
                && item.key == latest.key
                && item.trial_id == latest.trial_id
                && item.attempt_id == latest.attempt_id
                && item.assessment_digest == latest.assessment_digest
        })
}

#[cfg(test)]
mod tests;
