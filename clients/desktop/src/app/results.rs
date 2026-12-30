use super::{widgets::*, *};
use airstrike_sdk::ReportFormat;

mod calibration;

#[derive(Default)]
pub(super) struct Review {
    human: calibration::HumanReview,
    report: Option<(Uuid, i32, ReportFormat, Arc<String>)>,
    replay: Option<(Uuid, i32, Assessment)>,
    filter: String,
    attention: bool,
    provisional: bool,
}

pub(super) fn previous<'a>(runs: &'a [RunSummary], current: &RunSummary) -> Option<&'a RunSummary> {
    runs.iter().find(|other| {
        other.created_at < current.created_at
            && other.scope == current.scope
            && other.status.terminal()
    })
}

pub(super) fn comparison(ui: &mut Ui, current: &RunSummary, earlier: &RunSummary) {
    let (a, b) = (&current.counts, &earlier.counts);
    ui.label(format!(
        "Since {}   •   {:+} failed   •   {:+} blocked   •   {:+} errors   •   {:+} passed",
        short(earlier.id),
        i64::from(a.fail) - i64::from(b.fail),
        i64::from(a.blocked) - i64::from(b.blocked),
        i64::from(a.error) - i64::from(b.error),
        i64::from(a.pass) - i64::from(b.pass)
    ));
    if current.digest != earlier.digest {
        ui.weak("The scope matches, but the plan changed. Compare the frozen definitions before interpreting these counts.");
    }
}

impl Session {
    pub(super) fn results(&mut self, ui: &mut Ui) {
        title(ui, Page::Results.title());
        self.run_picker(ui);
        let Some(run) = self.work.execution.run.clone() else {
            return;
        };
        let identity = (run.target_id, run.id, run.revision);
        let (target, id, revision) = identity;
        let assessment = &run.assessment;
        let coverage = &assessment.coverage;
        ui.horizontal_wrapped(|ui| {
            assessment_summary(ui, self.theme, assessment);
            if ui.link("View jobs").clicked() {
                self.open_run(id, None);
            }
            if ui.link(Page::Matrix.title()).clicked() {
                self.frozen_matrix();
            }
        });
        ui.label(format!(
            "{} evaluated   •   {} selected   •   {} applicable   •   {}   •   {} excluded",
            coverage.evaluated,
            coverage.selected,
            coverage.applicable,
            quantity(coverage.gaps as usize, "gap"),
            coverage.excluded
        ));
        if coverage.truncated {
            ui.colored_label(ui.visuals().warn_fg_color, "Coverage is truncated.");
        }
        if let Some(summary) = self.work.history.rows.iter().find(|s| s.id == id)
            && let Some(before) = previous(&self.work.history.rows, summary)
        {
            comparison(ui, summary, before);
        }
        section(ui, "Reports and replay");
        ui.horizontal_wrapped(|ui| {
            for (format, caption) in [
                (ReportFormat::Text, "Text"),
                (ReportFormat::Json, "JSON"),
                (ReportFormat::Html, "HTML"),
            ] {
                if action(
                    ui,
                    caption,
                    self.net.busy(Slot::Report).then_some("Loading a report."),
                ) {
                    self.net.read(
                        Slot::Report,
                        move |api| async move { api.report(target, id, format).await },
                        move |app, text| {
                            app.work.review.report = Some((id, revision, format, Arc::new(text)))
                        },
                    );
                }
            }
            if action(
                ui,
                "Replay assessment",
                self.net.busy(Slot::Replay).then_some("Replaying…"),
            ) {
                self.net.read(
                    Slot::Replay,
                    move |api| async move { api.replay(target, id).await },
                    move |app, result| app.work.review.replay = Some((id, revision, result)),
                );
            }
            if self.net.busy(Slot::Replay) || self.net.busy(Slot::Report) {
                ui.spinner();
            }
        });
        if let Some((source, rev, result)) = self.work.review.replay.as_ref()
            && *source == id
        {
            if *rev != revision {
                ui.weak("A newer run revision is available. Replay to compare again.");
            } else if result.digest == assessment.digest {
                ui.label("Replay matches the stored assessment.");
            } else {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Replay differs from the stored assessment. Review the evaluator and verdicts.",
                );
            }
            ui.collapsing("Replay record", |ui| json(ui, result));
        }
        if let Some((source, rev, format, text)) = self.work.review.report.clone()
            && source == id
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{format:?} report   •   Run revision {rev}"));
                if rev != revision {
                    ui.weak("A newer run revision is available.");
                }
                if ui.button("Export…").clicked() {
                    self.export(
                        format!("{format:?} report for {}", short(id)),
                        text.as_bytes().to_vec(),
                    );
                }
                if ui.button("Close report").clicked() {
                    self.work.review.report = None;
                }
            });
            ScrollArea::both()
                .id_salt("report")
                .max_height(280.)
                .show(ui, |ui| {
                    ui.monospace(display_text(&text));
                });
        }
        let references = self.judge_review(ui, &run);
        section(ui, "Recorded assertions");
        let state = &mut self.work.review;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.filter)
                    .desired_width(310.)
                    .hint_text("Filter by step, expected behavior or reason"),
            );
            ui.checkbox(&mut state.attention, "Needs attention");
            ui.checkbox(&mut state.provisional, "Provisional only");
        });
        let q = state.filter.to_lowercase();
        let attention = state.attention;
        let mut checks: Vec<_> = assessment
            .checks
            .iter()
            .filter(|check| {
                let reason = check.display_reason();
                (!attention || check.provisional || check.verdict != Verdict::Pass)
                    && (!state.provisional || check.provisional)
                    && (q.is_empty()
                        || format!("{} {} {}", check.step, check.behavior, check.reason)
                            .to_lowercase()
                            .contains(&q)
                        || (reason != check.reason && reason.to_lowercase().contains(&q)))
            })
            .collect();
        checks.sort_by_key(|r| match r.verdict {
            Verdict::Fail => 0,
            Verdict::Error | Verdict::Blocked | Verdict::Inconclusive => 1,
            Verdict::Pass => 3,
            _ => 2,
        });
        if checks.is_empty() {
            ui.weak("No matching assertions.");
        }
        for check in checks {
            if let Some(job) = run
                .jobs
                .iter()
                .find(|j| j.assignment_key == check.assignment_key)
            {
                if ui
                    .link(format!("Job {}    •    {}", short(job.id), job.host))
                    .clicked()
                {
                    self.open_run(id, Some(job.id));
                }
                self.check(ui, &run, job, check);
            } else {
                ui.label(format!(
                    "{}   •   {}    {}",
                    check.behavior,
                    check.verdict,
                    display_text(check.display_reason())
                ));
            }
            if let Some(references) = &references {
                self.human_reference(ui, references, check);
            }
            ui.separator();
        }
    }
}

#[test]
fn assertion_search_accepts_both_the_displayed_reason_and_the_frozen_reason() {
    let ctx = Context::default();
    let client = Client::new("http://127.0.0.1:0", "test-only").unwrap();
    let mut app = Session::new(Network::new(&ctx, client), Theme::MaterialLight);
    let mut run = Run::default();
    run.assessment.checks.push(CheckResult {
        key: "sample".into(),
        verdict: Verdict::Error,
        reason: "Missing behavior in the plan".into(),
        provisional: true,
        ..Default::default()
    });
    app.work.execution.selected = Some(run.id);
    for (query, has_job) in [("expected behavior", false), ("missing behavior", true)] {
        if has_job {
            run.jobs.push(Job::default());
        }
        app.work.execution.run = Some(Arc::new(run.clone()));
        app.work.review.filter = query.into();
        let mut frame = ctx.run_ui(Default::default(), |ui| app.results(ui));
        frame.textures_delta.clear();
        for label in [
            "Recorded assertions",
            "1 provisional assertion",
            "Missing expected behavior in the plan",
        ] {
            assert!(
                frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text().contains(label)
                )),
                "Missing {label} for {query}"
            );
        }
        let saved = app.work.execution.run.as_ref().unwrap();
        assert_eq!(
            saved.assessment.checks[0].reason,
            "Missing behavior in the plan"
        );
    }
}
