//! The HTML and terminal encoders consume the same sections. Extension
//! content never controls the table order or filters individual results.

use super::metrics::metrics;
use airstrike_model::{Run, Verdict};
use std::fmt::Display;

/// Make controls, line breaks and Unicode direction overrides visible in
/// record data. Values cannot emit terminal commands or insert fake rows.
pub(super) fn clean(value: impl Display) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        if c.is_control()
            || matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) enum Field {
    Text(String),
    Decision(Verdict),
    Job { number: usize, id: uuid::Uuid },
    JobRef { number: usize, trial: u32 },
    AttemptRef(uuid::Uuid),
    Attempt(uuid::Uuid),
}

impl Field {
    pub fn display(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Job { number, id } => format!("{number} · {id}"),
            Self::JobRef { number, trial } => format!("Job {number} · trial {trial}"),
            Self::AttemptRef(id) | Self::Attempt(id) => id.to_string(),
            Self::Decision(v) => v.to_string().replace('_', " ").to_uppercase(),
        }
    }
}

pub(super) fn text(value: impl Display) -> Field {
    Field::Text(clean(value))
}

pub(super) trait Encoder {
    fn start(&mut self, section: &'static str, headers: &[&'static str]);
    fn row(&mut self, values: &[Field]);
    fn end(&mut self);
}

pub(super) fn table<const N: usize>(
    out: &mut impl Encoder,
    section: &'static str,
    headers: [&'static str; N],
    rows: impl IntoIterator<Item = [Field; N]>,
) {
    let mut rows = rows.into_iter().peekable();
    if rows.peek().is_some() {
        out.start(section, &headers);
        for row in rows {
            out.row(&row);
        }
        out.end();
    }
}

pub(super) fn write(out: &mut impl Encoder, run: &Run) {
    let a = &run.assessment;
    let coverage = &a.coverage;
    let total = &a.counts;
    table(
        out,
        "Snapshot",
        ["Record", "Value"],
        [
            [text("Official verdict"), Field::Decision(a.verdict)],
            [text("Execution"), text(run.status)],
            [text("Run"), text(run.id)],
            [text("Target"), text(run.target_id)],
            [
                text("Campaign"),
                text(optional(
                    &run.plan.scope.campaign,
                    "No campaign restriction",
                )),
            ],
            [
                text("Host"),
                text(optional(&run.plan.scope.host, "Any eligible host")),
            ],
            [text("Revision"), text(run.revision)],
            [text("Created"), text(run.created_at)],
            [
                text("Cutoff"),
                text(
                    run.finished_at
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "Open".into()),
                ),
            ],
        ],
    );
    table(
        out,
        "Coverage",
        ["Metric", "Ratio", "Unit"],
        metrics(run).map(|m| [text(m.name), text(&m), text(m.unit)]),
    );
    table(
        out,
        "Obligation counts",
        [
            "Pass",
            "Fail",
            "Error",
            "Blocked",
            "Inconclusive",
            "Running",
            "Not run",
        ],
        [[
            text(total.pass),
            text(total.fail),
            text(total.error),
            text(total.blocked),
            text(total.inconclusive),
            text(total.running),
            text(total.not_run),
        ]],
    );
    table(
        out,
        "Planning",
        [
            "Gaps",
            "Missing",
            "Excluded",
            "Unselected",
            "Not applicable",
            "Invalid",
            "Truncated",
        ],
        [[
            text(coverage.gaps),
            text(coverage.missing),
            text(coverage.excluded),
            text(coverage.unselected),
            text(coverage.not_applicable),
            text(coverage.invalid),
            text(coverage.truncated || run.plan.truncated),
        ]],
    );
    table(
        out,
        "Warnings",
        ["Plan warning"],
        run.plan.warnings.iter().map(|reason| [text(reason)]),
    );
    super::outcomes::write(out, run);
    super::history::write(out, run);
    provenance(out, run);
    super::extensions::write(out, &run.plan);
}

fn optional<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}

fn provenance(out: &mut impl Encoder, run: &Run) {
    let plan = &run.plan;
    let scope = &plan.scope;
    let campaign = plan
        .definition
        .campaigns
        .iter()
        .find(|c| c.key == scope.campaign);
    let policy = scope
        .policy
        .or_else(|| campaign.map(|c| c.policy))
        .unwrap_or_default();
    let mut fields = vec![
        [
            text("Source revision"),
            text(optional(&plan.source_revision, "Unspecified")),
        ],
        [text("Definition revision"), text(plan.revision)],
        [text("Policy"), text(policy)],
        [text("Seed"), text(scope.seed)],
        [text("Plan"), text(&plan.digest)],
        [text("Compiler"), text(&plan.compiler)],
        [text("Assessment"), text(&run.assessment.digest)],
        [text("Evaluator"), text(&run.assessment.evaluator)],
    ];
    if let Some(parent) = run.parent_run_id {
        fields.push([text("Parent run"), text(parent)]);
    }
    if !scope.cases.is_empty() {
        fields.push([text("Case filter"), text(scope.cases.join(", "))]);
    }
    if !scope.behaviors.is_empty() {
        fields.push([
            text("Expected behavior filter"),
            text(scope.behaviors.join(", ")),
        ]);
    }
    for (dimension, values) in &scope.when {
        fields.push([
            text(format!("Filter on {dimension}")),
            text(values.join(", ")),
        ]);
    }
    table(out, "Reproduction", ["Input", "Value"], fields);
}
