use super::*;

const VERDICTS: [Verdict; 3] = [Verdict::Pass, Verdict::Fail, Verdict::Inconclusive];

pub(super) fn draft_for(snapshot: &Snapshot, check: &CheckResult) -> Option<ReferenceInput> {
    if !reviewable(check) {
        return None;
    }
    Some(ReferenceInput {
        assessment_digest: snapshot.data.assessment_digest.clone(),
        key: check.key.clone(),
        trial_id: check.trial_id,
        attempt_id: check.attempt_id?,
        previous_id: snapshot.current(check).map(|r| r.id),
        // A human must explicitly choose a verdict, including corrections.
        verdict: Verdict::NotRun,
        reason: String::new(),
    })
}

fn same_check(draft: &ReferenceInput, check: &CheckResult) -> bool {
    draft.key == check.key
        && draft.trial_id == check.trial_id
        && Some(draft.attempt_id) == check.attempt_id
}

pub(super) fn denial(
    snapshot: &Snapshot,
    check: &CheckResult,
    draft: &ReferenceInput,
) -> Option<&'static str> {
    if !reviewable(check)
        || !same_check(draft, check)
        || snapshot.data.assessment_digest != draft.assessment_digest
        || snapshot.current(check).map(|r| r.id) != draft.previous_id
    {
        return Some(
            "The reference changed. Copy your notes and discard this draft before correcting the latest decision.",
        );
    }
    if !VERDICTS.contains(&draft.verdict) {
        return Some("Choose a verdict.");
    }
    if draft.reason.trim().is_empty() || draft.reason.len() > 1024 || draft.reason.contains('\0') {
        return Some("Give a reason of 1–1024 UTF-8 bytes without null characters.");
    }
    None
}

impl Session {
    pub(super) fn reference_form(&mut self, ui: &mut Ui, snapshot: &Snapshot, check: &CheckResult) {
        let blocked = self
            .denial(false)
            .or(self
                .net
                .busy(Slot::Calibration)
                .then_some("Loading references."))
            .or(self
                .work
                .review
                .human
                .refresh_needed
                .then_some("Refresh references first."));
        let editor = &mut self.work.review.human.draft;
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "Trial {}   •   Attempt {}",
                short(check.trial_id),
                check.attempt_id.map(short).unwrap_or_default()
            ))
            .on_hover_text(&check.key);
            if editor
                .as_ref()
                .is_none_or(|draft| !same_check(draft, check))
            {
                let label = if snapshot.current(check).is_some() {
                    "Correct reference"
                } else {
                    "Add reference"
                };
                if action(
                    ui,
                    label,
                    blocked.or(editor
                        .as_ref()
                        .map(|_| "Finish or discard the other draft first.")),
                ) {
                    *editor = draft_for(snapshot, check);
                }
            }
        });
        let Some(draft) = editor.as_mut().filter(|input| same_check(input, check)) else {
            return;
        };
        ui.add_enabled_ui(blocked.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Your verdict");
                for verdict in VERDICTS {
                    ui.selectable_value(&mut draft.verdict, verdict, verdict.to_string());
                }
            });
            ui.add(
                TextEdit::multiline(&mut draft.reason)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Explain the decision using this trial’s evidence."),
            );
        });
        let reason = blocked.or_else(|| denial(snapshot, check, draft));
        let submit = ui
            .horizontal_wrapped(|ui| {
                let label = if draft.previous_id.is_some() {
                    "Save correction"
                } else {
                    "Save reference"
                };
                let submit = call(ui, label, reason);
                ui.weak(format!("{} / 1024 bytes", draft.reason.len()));
                if let Some(reason) = reason {
                    ui.weak(reason);
                }
                submit
            })
            .inner;
        if submit {
            let request = draft.clone();
            self.record_reference(snapshot, request);
        }
    }

    fn record_reference(&mut self, snapshot: &Snapshot, input: ReferenceInput) {
        let (target, id) = (snapshot.data.target_id, snapshot.data.run_id);
        self.net.cancel(Slot::ReferenceHistory);
        self.work.review.human.history.clear();
        // Even a conflict leaves the draft intact, pinned to its original
        // previous_id. Further writes require the latest references.
        self.work.review.human.refresh_needed = true;
        let sent = input.clone();
        self.net.submit(
            move |api| async move { api.record_reference(target, id, &input).await },
            move |app, receipt| {
                let state = &mut app.work.review.human;
                if state.draft.as_ref() != Some(&sent)
                    || app.selected != Some(target)
                    || app.work.execution.selected != Some(id)
                {
                    return;
                }
                if receipt.run_id != id || receipt.target_id != target
                    || receipt.assessment_digest != sent.assessment_digest
                    || receipt.key != sent.key || receipt.trial_id != sent.trial_id
                    || receipt.attempt_id != sent.attempt_id || receipt.previous_id != sent.previous_id
                    || receipt.verdict != sent.verdict || receipt.reason != sent.reason.trim()
                {
                    app.error = Some("The receipt differs from the submitted reference. Refresh references to check the saved decision.".into());
                    return;
                }
                state.draft = None;
                app.notice = Some("Human reference saved. The official result is unchanged.".into());
                app.load_calibration(target, id);
            },
        );
    }
}
