//! An editor is bound to the displayed trial and its latest human reference.
//! Revalidate after asynchronous events, including between preview and "y".

use super::*;
use crate::review::{Decision, STALE, Subject, decisions};
use airstrike_model::{Access, Verdict};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

const VERDICTS: [Verdict; 3] = [Verdict::Pass, Verdict::Fail, Verdict::Inconclusive];

impl App {
    pub(super) fn compare_judgments(&mut self, id: Uuid) {
        let work = &mut self.work;
        let focus = work
            .sheet
            .selected(&work.route.position.cursor)
            .and_then(|row| {
                let job = match work.route.page {
                    Page::Job(_, job) => job,
                    Page::Run(_) => Uuid::parse_str(&row.id).ok()?,
                    _ => return None,
                };
                crate::review::focus(work.store.run(id)?, job, &row.id)
            });
        work.open(Page::Calibration(id));
        if let Some(key) = focus {
            work.route.position.cursor.select(key);
        }
    }

    fn current_review(&self, subject: &Subject) -> Result<Decision<'_>, &'static str> {
        let work = &self.work;
        let target = &work.store.detail.as_ref().ok_or(STALE)?.target;
        if target.archived || !matches!(target.access, Access::Operator | Access::Owner) {
            return Err("Review requires operator access on an active Target.");
        }
        if target.id != subject.target
            || work.queue.target() != Some(subject.target)
            || work.route.page != Page::Calibration(subject.run)
            || work
                .sheet
                .selected(&work.route.position.cursor)
                .is_none_or(|r| r.id != subject.row_id())
        {
            return Err(STALE);
        }
        let run = work.store.run(subject.run).ok_or(STALE)?;
        let report = work.store.calibration.as_ref().ok_or(STALE)?;
        decisions(run, report)?
            .into_iter()
            .find(|d| d.subject == *subject)
            .ok_or(STALE)
    }

    pub(super) fn open_review(&mut self, subject: Box<Subject>) -> Result<()> {
        let row = self.current_review(&subject).map_err(anyhow::Error::msg)?;
        let title = if row.reference.is_some() {
            "Correct reference"
        } else {
            "Human reference"
        };
        let form = Form::new(
            format!(
                "{title} · {} · Judge {}",
                row.check.behavior, row.check.verdict
            ),
            json!({
                "verdict": row.reference.map_or(Verdict::Inconclusive, |r| r.verdict),
                "reason": row.reference.map_or("", |r| r.reason.as_str()),
            }),
            vec![
                Entry::new("verdict", "Human verdict", Kind::choices(&VERDICTS))
                    .help("Compare against the evidence. Run results stay unchanged."),
                Entry::new("reason", "Reason", Kind::Multiline)
                    .required()
                    .help("Explain your decision in up to 1024 UTF-8 bytes."),
            ],
        )
        .submit_label("Review");
        self.edit(Purpose::Review(subject), form);
        Ok(())
    }

    pub(super) fn confirm_review(&mut self, subject: &Subject, value: Value) -> Result<()> {
        let row = self.current_review(subject).map_err(anyhow::Error::msg)?;
        let verdict: Verdict = serde_json::from_value(value["verdict"].clone())?;
        ensure!(
            VERDICTS.contains(&verdict),
            "Choose pass, fail or inconclusive."
        );
        let reason = value["reason"].as_str().context("Provide a reason.")?;
        ensure!(
            !reason.trim().is_empty() && reason.len() <= 1024 && !reason.contains('\0'),
            "Provide a reason of 1–1024 UTF-8 bytes without NUL characters."
        );
        let reason = reason.trim();
        let previous = row.reference.map_or_else(
            || "First human reference".to_owned(),
            |r| format!("Corrects human {} · {}", r.verdict, r.id),
        );
        self.confirm(
            "Record human reference?",
            format!(
                "{} · Judge {} · Human {verdict}\n{previous}\n\n{reason}\n\nOriginal result and Judge qualification stay unchanged. No model call.\n\nRun  {}\nCheck  {}\nTrial  {}\nAttempt  {}\nAssessment  {}",
                row.check.behavior, row.check.verdict, subject.run, subject.key, subject.trial,
                subject.attempt, subject.digest,
            ),
            Change::Reference(Box::new(subject.clone()), verdict, reason.into()),
        );
        Ok(())
    }

    pub(super) fn submit_confirmed(&mut self, change: Change) -> Result<(), &'static str> {
        if let Change::Reference(subject, ..) = &change {
            self.current_review(subject)?;
        }
        self.work.queue.write(change)
    }
}
