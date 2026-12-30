//! Build a bounded view of the requested run from canonical results.
//! The view contains no raw logs, attachments or private provider receipts.

use airstrike_model::{ChatView, CheckResult, Run, Verdict};
use airstrike_storage::{Error, Result, Scope};
use serde_json::{Value, json};
use uuid::Uuid;

mod focus;
mod incident;

pub(super) async fn history(
    scope: &Scope,
    request: &str,
    reference: &str,
    view: Option<&ChatView>,
) -> Result<Value> {
    if view.is_some_and(|view| view.target_id != scope.target_id()) {
        return Err(Error::Forbidden);
    }
    let incident = if let Some(view) = view.filter(|v| v.kind == "incident") {
        let id = view.key.parse().map_err(|_| Error::NotFound)?;
        Some(incident::resolve(view, &scope.incident(id).await?)?)
    } else {
        None
    };
    let view = incident.as_ref().map(|(focus, _)| focus).or(view);
    let ids = requested_runs(request, view.and_then(|v| v.run_id), reference);
    let history = scope.chat_history(&ids).await?;
    let report = match history.selected_run {
        Some(id) => {
            let run = scope.run(id).await?;
            if run.id != id
                || run.target_id != scope.target_id()
                || run.plan.target_id != run.target_id
            {
                return Err(Error::NotFound);
            }
            let selection = view.map(|v| focus::select(&run, v)).transpose()?.flatten();
            summarize(&run, selection)
        }
        None => Value::Null,
    };
    let recent: Vec<_> = history
        .runs
        .iter()
        .map(|r| {
            json!({
                "id":r.id, "status":r.status, "created_at":r.created_at,
                "matrix":r.scope.matrix,"campaign":r.scope.campaign,"host":r.scope.host,
                "jobs":r.job_count, "counts":r.counts,
            })
        })
        .collect();
    Ok(json!({
        "reviewed_incident":incident.map(|(_, summary)| summary),
        "reviewed_run":report,
        "recent_runs":recent, "total_runs":history.run_count,
        "recent_revisions":history.revisions,
        "total_revisions":history.revision_count,
    }))
}

/// Explicit user references take precedence over references supplied by
/// the client. Storage resolves them in order within this Target only.
fn requested_runs(request: &str, selected: Option<Uuid>, reference: &str) -> Vec<Uuid> {
    fn ids(input: &str) -> impl Iterator<Item = Uuid> + '_ {
        input
            .split(|c: char| c != '-' && !c.is_ascii_hexdigit())
            .filter_map(|word| word.parse().ok())
    }
    ids(request).chain(selected).chain(ids(reference)).collect()
}

fn excerpt(input: &str) -> String {
    let input = crate::agents::sanitize(input);
    if input.len() <= 512 {
        return input;
    }
    format!("{}…", &input[..input.floor_char_boundary(512)])
}

pub(super) fn report(run: &Run) -> Value {
    summarize(run, None)
}

fn summarize(run: &Run, selection: Option<focus::Focus<'_>>) -> Value {
    let assessment = &run.assessment;
    let (details, summary) = match selection {
        Some(focus) => (sample(focus.checks.iter().copied()), Some(focus.summary)),
        None => (sample(assessment.checks.iter()), None),
    };
    json!({
        "id":run.id,"status":run.status,"revision":run.revision,
        "target_revision":run.plan.revision,"digest":run.plan.digest,
        "source_revision":run.plan.source_revision,
        "created_at":run.created_at,"finished_at":run.finished_at,
        "verdict":assessment.verdict,"counts":assessment.counts,"coverage":assessment.coverage,
        "check_sample_scope":if summary.is_some() { "selection" } else { "run" },
        "selection":summary,
        "check_sample":details,"total_checks":assessment.checks.len()
    })
}

fn sample<'a>(checks: impl Iterator<Item = &'a CheckResult> + Clone) -> Vec<Value> {
    let mut details = Vec::new();
    for passing in [false, true] {
        for check in checks
            .clone()
            .filter(|c| (c.verdict == Verdict::Pass && !c.provisional) == passing)
            .take(24 - details.len())
        {
            details.push(json!({
                "key":check.key,"behavior":check.behavior,"step":check.step,
                "assignment":check.assignment_key,"trial":check.trial_id,"attempt":check.attempt_id,
                "verdict":check.verdict,"provisional":check.provisional,
                "reason":excerpt(check.display_reason()),
                "expected":excerpt(&check.expected),"actual":excerpt(&check.actual),
            }));
        }
    }
    details
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_target_runs_precede_attached_client_references() {
        let user = Uuid::now_v7();
        let other = Uuid::now_v7();
        let selected = Uuid::now_v7();
        let attached = Uuid::now_v7();
        let question = format!("Summarize run {user}. Compare with ({other}).");
        assert_eq!(
            requested_runs(&question, Some(selected), &format!("Run {attached}")),
            [user, other, selected, attached]
        );
        assert!(requested_runs("Summarize the latest run", None, "").is_empty());
    }

    #[test]
    fn reported_sample_prioritizes_failures_and_preserves_evidence_links() {
        let mut run = Run::default();
        run.assessment.checks = vec![
            CheckResult {
                verdict: Verdict::Pass,
                ..Default::default()
            };
            35
        ];
        let attempt = Uuid::now_v7();
        run.assessment.checks.push(CheckResult {
            verdict: Verdict::Fail,
            attempt_id: Some(attempt),
            actual: "ắ".repeat(300),
            ..Default::default()
        });
        let evidence = report(&run);
        assert_eq!(evidence["total_checks"], 36);
        assert_eq!(evidence["check_sample"].as_array().unwrap().len(), 24);
        assert_eq!(evidence["check_sample"][0]["attempt"], attempt.to_string());
        assert!(
            evidence["check_sample"][0]["actual"]
                .as_str()
                .unwrap()
                .ends_with('…')
        );
    }
}
