//! Evidence is read as inert text. Artifacts and reports are only saved at a
//! path explicitly chosen by the user, never at a name supplied by a Target.
use super::{runs::elapsed, widgets::*, *};
use airstrike_sdk::LogQuery;

pub(super) struct Export {
    label: String,
    path: String,
    bytes: Arc<Vec<u8>>,
    error: Option<String>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Source {
    run: Uuid,
    job: Option<Uuid>,
    attempt: Option<Uuid>,
}

#[derive(Default)]
pub(super) struct Feed {
    source: Option<Source>,
    page: LogPage,
    after: i64,
    prior: Vec<i64>,
    follow: bool,
    jump: bool,
    seek_step: bool,
    exact_step: bool,
    drained: bool,
    poll_at: Option<Instant>,
    search: String,
    step: String,
    origin: String,
    level: String,
    time: String,
}

impl Feed {
    fn move_to(&mut self, cursor: i64) {
        self.after = cursor;
        self.page = LogPage {
            next: cursor,
            ..Default::default()
        };
        self.poll_at = Some(Instant::now());
    }

    fn accept(&mut self, mut page: LogPage) {
        let previous = self.page.next;
        page.entries.retain(|entry| entry.sequence > previous);
        if self.page.entries.len() + page.entries.len() > 200 {
            self.prior.push(self.after);
            self.move_to(previous);
        }
        self.page.entries.extend(page.entries);
        self.page.next = page.next.max(previous);
        self.page.more = page.more && page.next > previous;
        if self.seek_step
            && (self.drained || self.page.entries.iter().any(|e| e.step_key == self.step))
        {
            // A specific check may live on a page well before the live tail.
            self.follow = false;
            self.seek_step = false;
        }
        self.poll_at = if self.follow {
            Some(Instant::now() + Duration::from_millis(if self.page.more { 20 } else { 1200 }))
        } else {
            None
        };
    }

    fn matches(&self, entry: &LogEntry) -> bool {
        if self.exact_step && !self.step.is_empty() && self.step != entry.step_key {
            return false;
        }
        [
            (&self.step, entry.step_key.as_str()),
            (&self.origin, entry.source.as_str()),
            (&self.level, entry.level.as_str()),
            (&self.search, entry.message.as_str()),
        ]
        .into_iter()
        .all(|(pattern, text)| {
            pattern.is_empty() || text.to_lowercase().contains(&pattern.to_lowercase())
        }) && (self.time.is_empty()
            || entry
                .observed_at
                .format("%Y-%m-%d %H:%M:%S%.3fZ")
                .to_string()
                .contains(&self.time)
            || entry.observed_at.to_rfc3339().contains(&self.time))
    }
}

impl Session {
    pub(super) fn export(&mut self, label: String, bytes: Vec<u8>) {
        self.work.export = Some(Export {
            label,
            path: String::new(),
            bytes: Arc::new(bytes),
            error: None,
        });
    }

    pub(super) fn export_modal(&mut self, ctx: &Context) {
        let Some(data) = self.work.export.as_mut() else {
            return;
        };
        let pending = self.net.busy(Slot::Export);
        let mut close = false;
        egui::Modal::new(egui::Id::unique("save-export")).show(ctx, |ui| {
            ui.set_width(480.);
            title(ui, "Save export");
            ui.label(format!(
                "{}    {} bytes",
                display_text(&data.label),
                data.bytes.len()
            ));
            ui.weak("Choose a new file. Existing files will be left untouched.");
            crate::inputs::field(ui, "Destination", &mut data.path);
            if let Some(error) = &data.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.horizontal(|ui| {
                let reason = (data.path.trim().is_empty() || pending)
                    .then_some("Enter a destination and wait for any pending save.");
                if call(ui, "Save", reason) {
                    let bytes = data.bytes.clone();
                    let file = data.path.trim().to_owned();
                    self.net.read(
                        Slot::Export,
                        move |_| async move {
                            let result = tokio::task::spawn_blocking(move || {
                                airstrike_sdk::save_export(file, &bytes)
                            })
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|r| r.map_err(|e| e.to_string()));
                            Ok(result)
                        },
                        |app, result| match result {
                            Ok(()) => {
                                app.work.export = None;
                                app.notice = Some("Saved export.".to_owned());
                            }
                            Err(error) => {
                                if let Some(state) = app.work.export.as_mut() {
                                    state.error = Some(error);
                                }
                            }
                        },
                    );
                }
                if action(ui, "Cancel", pending.then_some("Saving…")) {
                    close = true;
                }
            });
        });
        if close {
            self.work.export = None;
        }
    }

    pub(super) fn follow(
        &mut self,
        run: Uuid,
        job: Option<Uuid>,
        attempt: Option<Uuid>,
        step: String,
    ) {
        self.net.cancel(Slot::Logs);
        self.work.feed = Feed {
            source: Some(Source { run, job, attempt }),
            follow: true,
            jump: true,
            seek_step: !step.is_empty(),
            exact_step: !step.is_empty(),
            step,
            poll_at: Some(Instant::now()),
            ..Default::default()
        };
        self.fetch_logs();
    }

    fn fetch_logs(&mut self) {
        let feed = &mut self.work.feed;
        let (Some(target), Some(source)) = (self.selected, feed.source) else {
            return;
        };
        let query = LogQuery {
            job_id: source.job,
            attempt_id: source.attempt,
            after: feed.page.next,
            limit: 200,
        };
        let terminal = self
            .work
            .execution
            .run
            .as_ref()
            .is_some_and(|r| r.id == source.run && r.status.terminal());
        // A transport error leaves the cursor intact. Try it again after the
        // Target snapshot has been refreshed.
        feed.poll_at = Some(Instant::now() + Duration::from_secs(5));
        self.net.read(
            Slot::Logs,
            move |api| async move { api.logs(target, source.run, &query).await },
            move |app, page| {
                if app.work.feed.source == Some(source) {
                    app.work.feed.drained = terminal && !page.more;
                    app.work.feed.accept(page);
                }
            },
        );
    }

    pub(super) fn logs(&mut self, ui: &mut Ui, run: &Run) {
        let busy = self.net.busy(Slot::Logs);
        let feed = &mut self.work.feed;
        let Some(source) = feed.source.filter(|s| s.run == run.id) else {
            return;
        };
        let mut close = false;
        let mut reload = false;
        let mut cancel = false;
        if std::mem::take(&mut feed.jump) {
            ui.scroll_to_cursor(Some(Align::Min));
        }
        section(ui, "Logs");
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Run {}", short(run.id)));
            if let Some(job) = source.job {
                ui.label(format!("Job {}", short(job)));
            }
            if let Some(attempt) = source.attempt {
                ui.label(format!("Attempt {}", short(attempt)));
            }
            if ui
                .button(if feed.follow {
                    "Pause follow"
                } else {
                    "Follow"
                })
                .clicked()
            {
                feed.seek_step = false;
                feed.follow = !feed.follow;
                if feed.follow {
                    reload = true;
                } else {
                    cancel = true;
                    feed.poll_at = None;
                }
            }
            if action(
                ui,
                "Older",
                feed.prior.is_empty().then_some("At the first page."),
            ) && let Some(cursor) = feed.prior.pop()
            {
                feed.follow = false;
                feed.seek_step = false;
                feed.move_to(cursor);
                reload = true;
            }
            if action(
                ui,
                "Newer",
                (!feed.page.more)
                    .then_some("No later page known. Refresh or follow for new entries."),
            ) {
                feed.follow = false;
                feed.seek_step = false;
                feed.prior.push(feed.after);
                feed.move_to(feed.page.next);
                reload = true;
            }
            if ui.button("Refresh logs").clicked() {
                reload = true;
            }
            if ui.button("Close logs").clicked() {
                close = true;
            }
            if busy {
                ui.spinner();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut feed.search)
                    .hint_text("Search page")
                    .desired_width(170.),
            );
            let step_changed = ui
                .add(
                    TextEdit::singleline(&mut feed.step)
                        .hint_text("Step")
                        .desired_width(100.),
                )
                .changed();
            let mode_changed = ui.checkbox(&mut feed.exact_step, "Exact step").changed();
            if step_changed || mode_changed {
                feed.seek_step = false;
            }
            for (field, hint, width) in [
                (&mut feed.origin, "Source / phase", 115.),
                (&mut feed.level, "Level", 85.),
                (&mut feed.time, "UTC time", 110.),
            ] {
                ui.add(
                    TextEdit::singleline(field)
                        .hint_text(hint)
                        .desired_width(width),
                );
            }
        });
        let matches = feed.page.entries.iter().filter(|e| feed.matches(e));
        let mut output = String::new();
        let mut visible = 0;
        use std::fmt::Write;
        for entry in matches {
            visible += 1;
            let _ = writeln!(
                &mut output,
                "#{} {} {} {} {}  {}",
                entry.sequence,
                entry.observed_at.format("%Y-%m-%d %H:%M:%S%.3fZ"),
                display_text(&entry.source),
                display_text(&entry.level),
                display_text(&entry.step_key),
                display_text(&entry.message)
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "Cursor {} to {}   •   {visible} of {} visible on this page",
                feed.after,
                feed.page.next,
                feed.page.entries.len()
            ));
            if ui.button("Copy visible logs").clicked() {
                ui.ctx().copy_text(output.clone());
            }
        });
        Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ScrollArea::both()
                    .id_salt("output")
                    .max_height(330.)
                    .stick_to_bottom(feed.follow)
                    .show(ui, |ui| {
                        if output.is_empty() {
                            ui.weak(if feed.seek_step {
                                "Looking for this step…"
                            } else if busy {
                                "Reading logs…"
                            } else {
                                "No matching entries on this page."
                            });
                        } else {
                            ui.monospace(output);
                        }
                    });
            });
        if close {
            self.net.cancel(Slot::Logs);
            self.work.feed = Feed::default();
        } else if cancel {
            self.net.cancel(Slot::Logs);
        } else if reload
            || (!busy
                && !self.stale
                && feed.follow
                && !feed.drained
                && feed.poll_at.is_some_and(|at| Instant::now() >= at))
        {
            self.fetch_logs();
        }
    }

    pub(super) fn attempts(&mut self, ui: &mut Ui, run: &Run, job: &Job) {
        if ui.button("Job logs").clicked() {
            self.follow(run.id, Some(job.id), None, String::new());
        }
        for trial in &job.trials {
            ui.strong(format!(
                "Trial {}   •   {}",
                trial.ordinal,
                quantity(trial.attempts.len(), "attempt")
            ));
            for attempt in &trial.attempts {
                ui.push_id(attempt.id, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!(
                            "Attempt {}    {}    {}",
                            attempt.ordinal,
                            attempt.status,
                            elapsed(Some(attempt.started_at), attempt.finished_at)
                        ));
                        if ui.button("Attempt logs").clicked() {
                            self.follow(run.id, Some(job.id), Some(attempt.id), String::new());
                        }
                    });
                    if !attempt.reason.is_empty() {
                        ui.label(display_text(&attempt.reason));
                    }
                    for result in run
                        .assessment
                        .checks
                        .iter()
                        .filter(|r| r.attempt_id == Some(attempt.id))
                    {
                        self.check(ui, run, job, result);
                    }
                    for o in &attempt.observations {
                        ui.collapsing(
                            format!(
                                "{}    {}    {} ms    {}",
                                o.step,
                                o.state,
                                o.duration_ms,
                                o.observed_at.format("%H:%M:%S UTC")
                            ),
                            |ui| {
                                if let Some(status) = o.http_status {
                                    ui.label(format!("HTTP    {status}"));
                                }
                                if let Some(code) = o.exit_code {
                                    ui.label(format!("Exit code    {code}"));
                                }
                                for (title, text) in [
                                    ("Message", &o.message),
                                    ("Standard output", &o.stdout),
                                    ("Standard error", &o.stderr),
                                ] {
                                    if !text.is_empty() {
                                        ui.strong(title);
                                        ui.monospace(display_text(text));
                                    }
                                }
                                if !o.data.is_null() {
                                    ui.collapsing("Structured data", |ui| json(ui, &o.data));
                                }
                                if !o.grades.is_empty() {
                                    ui.collapsing("Judge verdicts and citations", |ui| {
                                        json(ui, &o.grades)
                                    });
                                }
                                for artifact in &o.files {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(format!(
                                            "{}   •   {}   •   {} bytes",
                                            display_text(&artifact.name),
                                            artifact.media_type,
                                            artifact.bytes
                                        ));
                                        if action(
                                            ui,
                                            "Save artifact",
                                            self.net.busy(Slot::Artifact).then_some("Downloading…"),
                                        ) {
                                            let (target, run_id, artifact_id) =
                                                (run.target_id, run.id, artifact.id);
                                            let name = artifact.name.clone();
                                            self.net.read(
                                                Slot::Artifact,
                                                move |api| async move {
                                                    api.artifact(target, run_id, artifact_id).await
                                                },
                                                move |app, bytes| app.export(name, bytes),
                                            );
                                        }
                                    });
                                    ui.monospace(&artifact.digest);
                                }
                            },
                        );
                    }
                });
            }
        }
    }

    pub(super) fn check(&mut self, ui: &mut Ui, run: &Run, job: &Job, check: &CheckResult) {
        ui.push_id((&check.key, check.trial_id, check.attempt_id), |ui| {
            ui.horizontal_wrapped(|ui| {
                light(
                    ui,
                    self.theme,
                    airstrike_sdk::verdict_light(check.verdict),
                    &check.verdict.to_string().replace('_', " "),
                );
                ui.label(format!("{}  /  {}", check.step, check.behavior));
                if check.provisional {
                    ui.weak("Provisional");
                }
                if ui.link("Log context").clicked() {
                    self.open_run(run.id, Some(job.id));
                    self.follow(run.id, Some(job.id), check.attempt_id, check.step.clone());
                }
            });
            ui.label(format!(
                "Expected    {}   •   Observed    {}",
                display_text(&check.expected),
                display_text(&check.actual)
            ));
            let reason = check.display_reason();
            if !reason.is_empty() {
                ui.weak(display_text(reason));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_do_not_duplicate_events_or_move_the_cursor_back() {
        let mut feed = Feed {
            follow: true,
            ..Default::default()
        };
        let page = |start, end| LogPage {
            entries: (start..=end)
                .map(|sequence| LogEntry {
                    sequence,
                    ..Default::default()
                })
                .collect(),
            next: end,
            more: false,
        };
        feed.accept(page(1, 120));
        feed.accept(page(120, 180));
        assert_eq!(feed.page.entries.len(), 180);
        feed.accept(page(181, 220));
        assert_eq!(feed.prior, [0]);
        assert_eq!(feed.after, 180);
        assert_eq!(feed.page.next, 220);
        feed.accept(page(160, 190));
        assert_eq!(feed.page.next, 220);
        assert_eq!(feed.page.entries.len(), 40);
    }

    #[test]
    fn checking_a_step_holds_its_exact_page_instead_of_skipping_to_the_tail() {
        let mut feed = Feed {
            follow: true,
            seek_step: true,
            exact_step: true,
            step: "save".into(),
            ..Default::default()
        };
        for (next, step_key) in [(1, "save-copy"), (2, "save")] {
            feed.accept(LogPage {
                entries: vec![LogEntry {
                    sequence: next,
                    step_key: step_key.into(),
                    ..Default::default()
                }],
                next,
                more: true,
            });
            assert_eq!(feed.follow, next == 1);
        }
        assert!(feed.poll_at.is_none());
        assert!(feed.page.more);
        assert!(!feed.matches(&feed.page.entries[0]));
        let actual = &feed.page.entries[1];
        feed.time = actual
            .observed_at
            .format("%Y-%m-%d %H:%M:%S%.3fZ")
            .to_string();
        assert!(feed.matches(actual));
    }
}
