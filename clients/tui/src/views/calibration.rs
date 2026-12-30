use super::*;
use crate::review::{Subject, decisions};
use std::collections::HashMap;

fn reference(item: &JudgeReference) -> String {
    let previous = item
        .previous_id
        .map_or_else(String::new, |id| format!("\nCorrects  {id}"));
    format!(
        "Human {} · {} UTC\n{}\nReviewer  {}\nReference  {}{}",
        item.verdict,
        item.created_at.format("%F %T"),
        item.reason,
        item.reviewer_id,
        item.id,
        previous
    )
}

fn group_row(group: &CalibrationGroup) -> Row {
    Row::new(
        format!("group:{}", group.behavior),
        format!("Comparison · {}", group.behavior),
        format!("{} · {}", group.judge, group.model),
    )
    .badge(Tone::Accent, format!("{}/{} reviewed", group.reviewed, group.eligible))
    .detail(format!(
        "Latest human reference per trial\n{} of {} eligible reviewed · {} unavailable\n{} Judge abstentions\n\nHuman pass  {}\nHuman fail  {}\nHuman inconclusive  {}\n\nAgreements  {}\nFalse accepts  {} of {} human failures\nFalse rejects  {} of {} human passes\nJudge abstentions with a decisive review  {}\n\n{} · {} · {} · {}\nRubric digest  {}\n\nThese comparisons describe only reviewed trials. They leave Judge qualification and results unchanged.",
        group.reviewed, group.eligible, group.unavailable, group.abstentions,
        group.reference_pass, group.reference_fail, group.reference_inconclusive,
        group.agreements, group.false_accepts, group.reference_fail, group.false_rejects,
        group.reference_pass, group.reviewed_abstentions, group.judge, group.provider,
        group.model, group.effort, group.rubric_digest
    ))
    .open("Read", Cmd::Inspect)
}

impl Context<'_> {
    pub fn calibration(&self, id: Uuid) -> Sheet {
        let mut page = Sheet::new(
            format!("Results · Judge review · Run {}", short(id)),
            "Human references leave the original assessment unchanged.",
            "Loading comparisons…",
        );
        let Some(run) = self.store.run(id) else {
            return page;
        };
        let Some(report) = self.store.calibration.as_ref().filter(|c| c.run_id == id) else {
            return page;
        };
        let Ok(rows) = decisions(run, report) else {
            page.empty = "Assessment changed. Press r to refresh.".into();
            return page;
        };
        page.subtitle = format!(
            "{} of {} reviewed · End for comparison counts · Original results preserved",
            report.references.len(),
            rows.len()
        );
        page.empty = "No provisional decisions available.".into();
        let jobs = run
            .jobs
            .iter()
            .map(|job| (job.assignment_key.as_str(), job.id))
            .collect::<HashMap<_, _>>();
        for decision in rows {
            let s = decision.subject;
            let check = decision.check;
            let (tone, label, summary) = match decision.reference {
                Some(item) => (
                    Tone::Accent,
                    format!("Human {}", item.verdict),
                    reference(item),
                ),
                None => (
                    Tone::Muted,
                    "Unreviewed".into(),
                    "No human reference yet.".into(),
                ),
            };
            let action = if decision.reference.is_some() {
                "Correct"
            } else {
                "Review"
            };
            let mut row = Row::new(
                s.row_id(),
                &check.behavior,
                format!("Judge {} · {}", check.verdict, short(s.trial)),
            )
            .badge(tone, label)
            .button(self.operator(Button::new('e', action, Cmd::Review(Box::new(s.clone())))))
            .detail(format!(
                "{}\n\n{}\n\nAssignment  {}\nAssertion  {}\nTrial  {}\nAttempt  {}\nAssessment  {}",
                run::check_text(check),
                summary,
                check.assignment_key,
                s.key,
                s.trial,
                s.attempt,
                s.digest,
            ));
            if let Some(job) = jobs.get(check.assignment_key.as_str()) {
                row = row
                    .open("Evidence", Cmd::Go(Page::Attempt(id, *job, s.attempt)))
                    .action(
                        'L',
                        "Attempt logs",
                        run::logs(id, Some(*job), Some(s.attempt)),
                    );
            }
            if decision.reference.is_some() {
                row = row.action('H', "History", Cmd::Go(Page::ReferenceHistory(Box::new(s))));
            }
            page.push(row);
        }
        for group in &report.groups {
            page.push(group_row(group));
        }
        page
    }

    pub fn reference_history(&self, subject: &Subject) -> Sheet {
        let mut page = Sheet::new(
            format!(
                "Results · Human references · Trial {}",
                short(subject.trial)
            ),
            "Up to 100 entries · newest first",
            "Loading review history…",
        );
        if let Some((_, items)) = self
            .store
            .reference_history
            .as_ref()
            .filter(|(s, _)| s.as_ref() == subject)
        {
            page.empty = "No human references recorded.".into();
            for item in items {
                page.push(
                    Row::new(
                        item.id,
                        item.created_at.format("%F %T UTC").to_string(),
                        item.reviewer_id.to_string(),
                    )
                    .badge(Tone::Accent, format!("Human {}", item.verdict))
                    .detail(format!(
                        "{}\n\nAssertion  {}\nTrial  {}\nAttempt  {}\nAssessment  {}",
                        reference(item),
                        item.key,
                        item.trial_id,
                        item.attempt_id,
                        item.assessment_digest
                    ))
                    .open("Read", Cmd::Inspect),
                );
            }
        }
        page
    }
}
