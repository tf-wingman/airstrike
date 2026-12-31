use crate::{
    Column, Counts, Coverage, Group, Rendered, ReportMeta, Template, coverage,
    layout::{Cell, Document, artifact, detail_link, text, verdict},
    render_log,
};
use airstrike_cases::Case;
use airstrike_executor::{AttemptResult, Campaign, Outcome, RunResult, Runner, VariantResult};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

mod methods;

/// Render the pinned campaign without reading the checkout or running tests.
/// Save the five files together so that local navigation stays revision-specific.
pub fn render(
    meta: &ReportMeta,
    plan: &Campaign,
    run: &RunResult,
    template: &Template,
) -> Result<Rendered> {
    template.validate()?;
    let view = View {
        meta,
        plan,
        run,
        template,
        coverage: coverage(meta, plan, run)?,
        cases: plan
            .cases
            .iter()
            .map(|case| ((case.id.as_str(), case.revision), case))
            .collect(),
    };
    let mut summary = Document::new(meta, template, false);
    let mut report = Document::new(meta, template, true);
    view.overview(&mut summary, false)?;
    view.overview(&mut report, true)?;
    view.pairwise(&mut summary, &mut report);
    view.details(&mut report);
    let (summary_md, summary_html) = summary.finish();
    let (report_md, report_html) = report.finish();
    Ok(Rendered {
        summary_md,
        summary_html,
        report_md,
        report_html,
        log_md: render_log(meta, run, template)?,
        counts: view.coverage.counts,
    })
}

struct View<'a> {
    meta: &'a ReportMeta,
    plan: &'a Campaign,
    run: &'a RunResult,
    template: &'a Template,
    coverage: Coverage,
    cases: BTreeMap<(&'a str, u32), &'a Case>,
}

impl View<'_> {
    fn case(&self, row: &VariantResult) -> Option<&Case> {
        self.cases
            .get(&(row.case_id.as_str(), row.revision))
            .copied()
    }

    fn field(&self, value: &str) -> Cell {
        if value.is_empty() {
            text(&self.template.missing)
        } else {
            text(value)
        }
    }

    fn review(&self, row: &VariantResult) -> &'static str {
        if self.meta.accepted.get(&row.case_id) == Some(&row.revision) {
            "Accepted"
        } else {
            "Draft"
        }
    }

    fn group(&self, group: Group, row: &VariantResult) -> String {
        let case = self.case(row);
        match group {
            Group::Case => Some(row.case_id.clone()),
            Group::Target => Some(row.target.clone()),
            Group::Suite => case.map(|c| c.suite_id.clone()),
            Group::Operation => case.map(|c| c.operation.clone()),
            Group::Outcome => Some(format!("{:?}", row.outcome)),
        }
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| self.template.missing.clone())
    }

    fn overview(&self, doc: &mut Document, detail: bool) -> Result<()> {
        let (meta, run, template) = (self.meta, self.run, self.template);
        let c = &self.coverage.counts;
        let accepted = run
            .results
            .iter()
            .filter(|row| self.review(row) == "Accepted")
            .map(|row| &row.case_id)
            .collect::<BTreeSet<_>>()
            .len();
        doc.table(
            &["Run", "State", "Trigger", "Scope", "Accepted cases"],
            [vec![
                text(&run.run_id),
                text(&run.state),
                self.field(&meta.trigger),
                self.field(&meta.scope),
                text(format!("{accepted} of {}", c.cases)),
            ]],
        );
        if c.selected == 0 {
            doc.paragraph("No variants were selected. No test passed.");
        }
        if matches!(run.state.as_str(), "stopped" | "interrupted" | "paused") {
            doc.paragraph(
                "Execution stopped before all work finished. Unconfirmed checks remain open.",
            );
        }
        let obligations = &self.coverage.obligations;
        doc.heading(&format!(
            "Required evidence gaps · {} of {}",
            c.required_gaps,
            obligations.len()
        ));
        if obligations.is_empty() {
            doc.paragraph("The frozen plan lists no required obligations.");
        } else if c.required_gaps > 0 {
            doc.paragraph("Each required obligation counts once, even if it has several gaps. Release evidence requires an accepted design.");
        }
        doc.paragraph("Release decisions require separate approval.");
        let outcomes = |label: &str, counts: &Counts| {
            vec![
                text(label),
                text(counts.selected),
                text(counts.passed),
                text(counts.failed),
                text(counts.blocked),
                text(counts.skipped),
                text(counts.incomplete),
                text(counts.unverified),
            ]
        };
        let mut columns = [
            "Assignments",
            "Selected",
            "Passed",
            "Failed",
            "Blocked",
            "Skipped",
            "Incomplete",
            "Unverified",
        ];
        doc.table(&columns, [outcomes("Total", c)]);
        doc.breakdown(
            "Reasons for missing or failed evidence",
            &["Obligation", "Missing or failed evidence"],
            obligations
                .iter()
                .flat_map(|(id, gaps)| gaps.iter().map(move |gap| vec![text(id), text(gap)])),
        );
        if detail {
            doc.breakdown(
                "Requirements linked to cases",
                &[
                    "Obligation",
                    "Case revision",
                    "Required variants",
                    "Required checks",
                    "Evidence",
                ],
                obligations.iter().filter_map(|(id, gaps)| {
                    let link = meta.required_links.get(id)?;
                    Some(vec![
                        text(id),
                        text(format!("{} r{}", link.case_id, link.revision)),
                        text(link.variant_ids.join(", ")),
                        text(link.check_ids.join(", ")),
                        text(if gaps.is_empty() { "Matched" } else { "Gap" }),
                    ])
                }),
            );
        }
        let issues = [
            ("Omission", &meta.omissions),
            ("Execution or parser issue", &run.issues),
            ("Unknown native ID", &run.unknown),
            ("Evidence unavailable", &meta.unavailable),
        ];
        doc.breakdown(
            "Other gaps",
            &["Other gaps", "Details"],
            issues.into_iter().flat_map(|(kind, items)| {
                items.iter().map(move |item| vec![text(kind), text(item)])
            }),
        );

        doc.heading("Coverage");
        doc.table(
            &["Case IDs", "Variants", "Generated trials", "Attempts"],
            [vec![
                text(c.cases),
                text(c.variants),
                text(self.trial_total()),
                text(c.attempts),
            ]],
        );
        let journeys = self
            .plan
            .selected
            .iter()
            .filter(|s| meta.journey_sources.contains_key(&s.case_id))
            .map(|s| &s.case_id)
            .collect::<BTreeSet<_>>()
            .len();
        if journeys > 0 {
            doc.paragraph(&format!("Journey IDs in the case count · {journeys}. A journey verifies only its own checks. Each source case needs its own evidence."));
        }
        doc.table(
            &[
                "Discovered",
                "Collected",
                "Selected",
                "Started",
                "Checked",
                "Completed",
            ],
            [vec![
                text(c.discovered),
                text(c.collected),
                text(c.selected),
                text(c.started),
                text(c.checked),
                text(c.completed),
            ]],
        );
        doc.paragraph("One assignment is one variant on one target. Checked means the runner observed a required behavior. Completed means it recorded all required checks and any required cleanup.");
        let by = template.summary.group_by;
        let mut groups = BTreeMap::<String, Counts>::new();
        for row in &run.results {
            groups.entry(self.group(by, row)).or_default().record(row)?;
        }
        let label = format!("{by:?}");
        columns[0] = &label;
        doc.breakdown(
            &format!("Results by {}", label.to_lowercase()),
            &columns,
            groups.iter().map(|(name, counts)| outcomes(name, counts)),
        );
        if run.results.iter().any(|row| row.outcome != Outcome::Passed) {
            doc.heading("Assignments that need attention");
            use Outcome::{Blocked, Failed, Incomplete, Skipped, Unverified};
            for outcome in [Failed, Incomplete, Blocked, Unverified, Skipped] {
                doc.breakdown(
                    &format!("{outcome:?} assignments"),
                    &["Case revision", "Variant", "Target", "Outcome", "Reason"],
                    run.results
                        .iter()
                        .enumerate()
                        .filter(|(_, row)| row.outcome == outcome)
                        .map(|(index, row)| {
                            vec![
                                detail_link(
                                    &format!("{} r{}", row.case_id, row.revision),
                                    index + 1,
                                ),
                                text(&row.variant_id),
                                self.field(&row.target),
                                verdict(row.outcome),
                                self.field(&row.reason),
                            ]
                        }),
                );
            }
        }
        doc.heading("Run inputs");
        if let Some(event) = run.events.first() {
            doc.paragraph(&format!(
                "First recorded event · {}",
                event.time.to_rfc3339()
            ));
        }
        doc.table(
            &[
                "Source revision",
                "Test revision",
                "Template",
                "Elapsed",
                "Runner time",
            ],
            [vec![
                self.field(&run.source_revision),
                self.field(&run.test_revision),
                text(format!(
                    "r{} · schema {}",
                    template.revision, template.schema_version
                )),
                text(template.duration_unit.format(run.elapsed_ms)),
                text(template.duration_unit.format(run.runner_ms)),
            ]],
        );
        doc.table(
            &["Target", "Build"],
            self.plan
                .targets
                .iter()
                .map(|target| vec![text(&target.id), self.field(&target.build)]),
        );
        if detail {
            let used: BTreeSet<_> = run.results.iter().map(|r| &r.profile_id).collect();
            doc.breakdown(
                "Runner profiles",
                &["Profile", "Runner", "Profile schema"],
                self.plan
                    .profiles
                    .iter()
                    .filter(|p| used.contains(&p.id))
                    .map(|profile| {
                        let runner = match profile.runner {
                            Runner::Pytest => "pytest",
                            Runner::Cargo => "cargo test",
                            Runner::Playwright => "Playwright Test",
                        };
                        vec![
                            text(&profile.id),
                            text(runner),
                            text(profile.schema_version),
                        ]
                    }),
            );
        }
        Ok(())
    }

    fn details(&self, doc: &mut Document) {
        let by = self.template.report.group_by;
        let mut groups = BTreeMap::<String, Vec<_>>::new();
        for (index, row) in self.run.results.iter().enumerate() {
            groups
                .entry(self.group(by, row))
                .or_default()
                .push((index + 1, row));
        }
        for (group, rows) in groups {
            doc.heading(&format!("{by:?} · {group}"));
            for (index, row) in rows {
                let case = self.case(row);
                let title = case.map_or("Missing case revision", |c| &c.title);
                doc.case(
                    index,
                    &format!(
                        "{} r{} · {} · {title}",
                        row.case_id, row.revision, row.variant_id
                    ),
                );
                if let Some(source) = self.meta.journey_sources.get(&row.case_id) {
                    doc.paragraph(&format!("Source procedure · {source}"));
                }
                doc.table(
                    &["Target", "Build", "Review", "Profile", "Outcome", "Reason"],
                    [vec![
                        self.field(&row.target),
                        self.field(&row.build),
                        text(self.review(row)),
                        self.field(&row.profile_id),
                        verdict(row.outcome),
                        self.field(&row.reason),
                    ]],
                );
                if let Some(case) = case {
                    self.method(doc, case);
                    doc.table(
                        &["Input", "ID", "Revision"],
                        [("Fixture", &case.fixtures), ("Rule", &case.rules)]
                            .into_iter()
                            .flat_map(|(kind, pins)| {
                                pins.iter()
                                    .map(move |(id, pin)| vec![text(kind), text(id), text(pin)])
                            }),
                    );
                    if !case.guarantee.is_empty() {
                        doc.paragraph(&case.guarantee)
                    }
                    if !case.obligation_ids.is_empty() {
                        doc.paragraph(&format!("Obligations · {}", case.obligation_ids.join(", ")));
                    }
                    if row.attempts.is_empty() {
                        let checks = case
                            .checks()
                            .filter(|c| c.required)
                            .map(|c| c.id.as_str())
                            .collect::<Vec<_>>();
                        doc.paragraph(&format!(
                            "No attempt recorded. Required checks without observations · {}",
                            checks.join(", ")
                        ));
                    }
                }
                self.attempts(doc, row);
            }
        }
    }

    fn attempts(&self, doc: &mut Document, row: &VariantResult) {
        let template = self.template;
        if !row.native_id.is_empty()
            && (row.attempts.is_empty() || !template.report.columns.contains(&Column::NativeId))
        {
            doc.paragraph(&format!("Native ID · {}", row.native_id));
        }
        let first_failure = row
            .attempts
            .iter()
            .find(|a| a.outcome == Outcome::Failed)
            .map(|a| a.attempt);
        let mut headings = vec!["Attempt", "Native result", "Outcome", "Cleanup", "Trials"];
        headings.extend(template.report.columns.iter().map(|col| match col {
            Column::NativeId => "Native ID",
            Column::Duration => "Duration",
            Column::Target => "Target",
            Column::Operation => "Operation",
            Column::Suite => "Suite",
        }));
        let optional =
            |value: Option<Outcome>| value.map_or_else(|| text(&template.missing), verdict);
        doc.table(
            &headings,
            row.attempts.iter().map(|attempt| {
                let mut label = if first_failure == Some(attempt.attempt) {
                    format!("{} · First failure", attempt.attempt)
                } else if !attempt.started
                    && !row.native_id.is_empty()
                    && attempt.native_outcome.is_none()
                {
                    format!("{} · Start unknown", attempt.attempt)
                } else if !attempt.started
                    && row.native_id.is_empty()
                    && attempt
                        .checks
                        .iter()
                        .any(|c| !c.manual_by.is_empty() && c.manual.is_none())
                {
                    format!("{} · Manual check due", attempt.attempt)
                } else if !attempt.started {
                    format!("{} · Did not start", attempt.attempt)
                } else {
                    attempt.attempt.to_string()
                };
                if attempt.native_attempt > 0 && attempt.native_attempt != attempt.attempt {
                    label.push_str(&format!(" · Native {}", attempt.native_attempt));
                }
                let mut cells = vec![
                    text(label),
                    optional(attempt.native_outcome),
                    verdict(attempt.outcome),
                    optional(attempt.cleanup),
                    self.trial_count(row, attempt)
                        .map_or_else(|| text("Unknown"), text),
                ];
                cells.extend(template.report.columns.iter().map(|col| match col {
                    Column::NativeId => self.field(&row.native_id),
                    Column::Duration => attempt.duration_ms.map_or_else(
                        || text(&template.missing),
                        |ms| text(template.duration_unit.format(ms)),
                    ),
                    Column::Target => self.field(&row.target),
                    Column::Operation => text(self.group(Group::Operation, row)),
                    Column::Suite => text(self.group(Group::Suite, row)),
                }));
                cells
            }),
        );
        doc.table(
            &["Attempt", "Reason"],
            row.attempts
                .iter()
                .filter(|a| !a.reason.is_empty() && a.reason != row.reason)
                .map(|a| vec![text(a.attempt), text(&a.reason)]),
        );
        self.checks(doc, row);
        doc.table(
            &["Attempt", &template.links.evidence],
            row.attempts.iter().flat_map(|attempt| {
                attempt
                    .evidence
                    .iter()
                    .map(move |file| vec![text(attempt.attempt), artifact(self.meta, file)])
            }),
        );
    }

    fn checks(&self, doc: &mut Document, row: &VariantResult) {
        let missing = &self.template.missing;
        let case = self.case(row);
        let observations = row.attempts.iter().flat_map(|attempt| {
            attempt
                .checks
                .iter()
                .map(move |check| (attempt.attempt, check))
        });
        doc.table(
            &[
                "Attempt", "Step", "Check", "Expected", "Observed", "Outcome", "Reason",
            ],
            observations.clone().map(|(number, check)| {
                let spec = case.and_then(|c| c.checks().find(|s| s.id == check.check_id));
                let mut name = check.check_id.clone();
                if let Some(spec) = spec.filter(|s| !s.observed.is_empty()) {
                    name.push_str(&format!(" · {}", spec.observed));
                }
                name.push_str(if check.required {
                    " · Required"
                } else {
                    " · Optional"
                });
                let checkpoint = if check.cleanup {
                    format!("{} · Cleanup", check.step_id)
                } else {
                    check.step_id.clone()
                };
                let comparison = match check.comparison.as_str() {
                    "eq" => "equals",
                    "ne" => "differs from",
                    "lt" => "less than",
                    "le" => "at most",
                    "gt" => "greater than",
                    "ge" => "at least",
                    other => other,
                };
                let unit = spec
                    .filter(|s| !s.unit.is_empty())
                    .map_or_else(String::new, |s| format!(" {}", s.unit));
                let tolerance = spec
                    .and_then(|s| s.tolerance)
                    .map_or_else(String::new, |t| format!(" ± {t}"));
                let expected = check.expected.as_ref().map_or_else(
                    || text(missing),
                    |v| text(format!("{comparison} {v}{tolerance}{unit}")),
                );
                let actual = check
                    .actual
                    .as_ref()
                    .map_or_else(|| text(missing), |v| text(format!("{v}{unit}")));
                vec![
                    text(number),
                    text(checkpoint),
                    text(name),
                    expected,
                    actual,
                    verdict(check.outcome),
                    self.field(&check.reason),
                ]
            }),
        );
        doc.table(
            &[
                "Attempt",
                "Manual check",
                "Assigned to",
                "Observer",
                "Time",
                "Action",
                "Judgment",
                &self.template.links.evidence,
            ],
            observations
                .filter(|(_, c)| !c.manual_by.is_empty())
                .map(|(number, check)| {
                    let manual = check.manual.as_ref();
                    let judgment = match manual.and_then(|m| m.judgment) {
                        Some(true) => "Confirmed",
                        Some(false) => "Rejected",
                        None => missing,
                    };
                    vec![
                        text(number),
                        text(&check.check_id),
                        text(&check.manual_by),
                        text(manual.map_or(missing, |m| &m.observer)),
                        manual.map_or_else(|| text(missing), |m| text(m.time.to_rfc3339())),
                        text(manual.map_or(missing, |m| &m.action)),
                        text(judgment),
                        text(manual.map_or(missing, |m| &m.evidence)),
                    ]
                }),
        );
    }
}

#[cfg(test)]
mod tests;
