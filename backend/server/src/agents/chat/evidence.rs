//! Build a bounded view of the requested run from canonical results.
//! The view contains no raw logs, attachments or private provider receipts.

use airstrike_model::{Run, RunSummary, Verdict};
use airstrike_storage::{Result, Scope};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) async fn history(scope: &Scope, request: &str, reference: &str) -> Result<Value> {
    let (runs, revisions) = tokio::try_join!(scope.runs(), scope.revisions())?;
    let selected = select(&runs, request, reference);
    let report = match selected {
        Some(id) => report(&scope.run(id).await?),
        None => Value::Null,
    };
    let recent: Vec<_> = runs
        .iter()
        .take(8)
        .map(|r| {
            json!({
                "id":r.id, "status":r.status, "created_at":r.created_at,
                "campaign":r.scope.campaign,"host":r.scope.host,
                "jobs":r.job_count, "counts":r.counts,
            })
        })
        .collect();
    Ok(json!({
        "reviewed_run":report,
        "recent_runs":recent, "total_runs":runs.len(),
        "recent_revisions":revisions.iter().take(8).collect::<Vec<_>>(),
        "total_revisions":revisions.len(),
    }))
}

fn select(runs: &[RunSummary], request: &str, reference: &str) -> Option<Uuid> {
    let mut ids = [request, reference]
        .into_iter()
        .flat_map(|input| input.split(|c: char| c != '-' && !c.is_ascii_hexdigit()))
        .filter_map(|word| word.parse::<Uuid>().ok())
        .peekable();
    if ids.peek().is_none() {
        return runs.first().map(|r| r.id);
    }
    let available: std::collections::HashSet<_> = runs.iter().map(|run| run.id).collect();
    ids.find(|id| available.contains(id))
}

fn excerpt(input: &str) -> String {
    if input.len() <= 512 {
        return input.to_owned();
    }
    format!("{}…", &input[..input.floor_char_boundary(512)])
}

pub(super) fn report(run: &Run) -> Value {
    let assessment = &run.assessment;
    let mut details = Vec::new();
    for passing in [false, true] {
        for check in assessment
            .checks
            .iter()
            .filter(|c| (c.verdict == Verdict::Pass && !c.provisional) == passing)
            .take(24 - details.len())
        {
            details.push(json!({
                "key":check.key,"behavior":check.behavior,"step":check.step,
                "assignment":check.assignment_key,"attempt":check.attempt_id,
                "verdict":check.verdict,"provisional":check.provisional,
                "reason":excerpt(&check.reason),
                "expected":excerpt(&check.expected),"actual":excerpt(&check.actual),
            }));
        }
    }
    json!({
        "id":run.id,"status":run.status,"revision":run.revision,
        "target_revision":run.plan.revision,"digest":run.plan.digest,
        "source_revision":run.plan.source_revision,
        "created_at":run.created_at,"finished_at":run.finished_at,
        "verdict":assessment.verdict,"counts":assessment.counts,"coverage":assessment.coverage,
        "check_sample":details,"total_checks":assessment.checks.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::CheckResult;

    #[test]
    fn explicit_target_run_wins_over_latest_and_foreign_references_are_ignored() {
        let runs = [
            RunSummary {
                id: Uuid::now_v7(),
                ..Default::default()
            },
            RunSummary {
                id: Uuid::now_v7(),
                ..Default::default()
            },
        ];
        let unknown = Uuid::now_v7().to_string();
        let question = format!("Summarize run {}.", runs[1].id);
        assert_eq!(select(&runs, &question, &unknown), Some(runs[1].id));
        assert_eq!(select(&runs, &unknown, &question), Some(runs[1].id));
        assert_eq!(select(&runs, &unknown, ""), None);
        assert_eq!(
            select(&runs, "Summarize the latest run", ""),
            Some(runs[0].id)
        );
        assert_eq!(select(&[], &question, ""), None);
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
