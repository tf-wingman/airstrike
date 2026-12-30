//! Human references belong to one attempt of a provisional Judge assertion.
//! Keep their identities separate from the current row and job selection.

use airstrike_model::{Calibration, CheckResult, JudgeReference, ReferenceInput, Run, Verdict};
use std::collections::HashMap;
use uuid::Uuid;

pub const STALE: &str =
    "Judge review changed. Close the editor, refresh and select the assertion again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub target: Uuid,
    pub run: Uuid,
    pub digest: String,
    pub key: String,
    pub trial: Uuid,
    pub attempt: Uuid,
    pub previous: Option<Uuid>,
}

fn row_id(trial: Uuid, attempt: Uuid, key: &str) -> String {
    format!("check:{trial}:{attempt}:{key}")
}

pub fn check_id(check: &CheckResult) -> String {
    row_id(
        check.trial_id,
        check.attempt_id.unwrap_or_default(),
        &check.key,
    )
}

/// Follow a selected check or attempt into the comparison. Opening from a
/// job summary starts with its first eligible decision.
pub fn focus(run: &Run, job_id: Uuid, selected: &str) -> Option<String> {
    let job = run.jobs.iter().find(|j| j.id == job_id)?;
    let mut checks = run
        .assessment
        .checks
        .iter()
        .filter(|check| check.assignment_key == job.assignment_key && eligible(run, check));
    let first = checks.clone().next()?;
    let attempt = Uuid::parse_str(selected).ok();
    let chosen = checks
        .find(|c| c.attempt_id == attempt || check_id(c) == selected)
        .unwrap_or(first);
    Some(check_id(chosen))
}

impl Subject {
    pub fn row_id(&self) -> String {
        row_id(self.trial, self.attempt, &self.key)
    }

    /// Only the human verdict and reason come from editable fields.
    pub fn input(&self, verdict: Verdict, reason: &str) -> ReferenceInput {
        ReferenceInput {
            assessment_digest: self.digest.clone(),
            key: self.key.clone(),
            trial_id: self.trial,
            attempt_id: self.attempt,
            previous_id: self.previous,
            verdict,
            reason: reason.into(),
        }
    }

    /// Earlier corrections share the subject but have distinct reference IDs.
    pub fn matches(&self, item: &JudgeReference) -> bool {
        item.target_id == self.target
            && item.run_id == self.run
            && item.assessment_digest == self.digest
            && item.key == self.key
            && item.trial_id == self.trial
            && item.attempt_id == self.attempt
    }
}

pub fn eligible(run: &Run, check: &CheckResult) -> bool {
    run.status.terminal()
        && check.provisional
        && matches!(
            check.verdict,
            Verdict::Pass | Verdict::Fail | Verdict::Inconclusive
        )
        && check.attempt_id.is_some_and(|id| !id.is_nil())
        && !check.trial_id.is_nil()
        && !check.key.trim().is_empty()
        && !run.assessment.digest.trim().is_empty()
}

pub struct Decision<'a> {
    pub subject: Subject,
    pub check: &'a CheckResult,
    pub reference: Option<&'a JudgeReference>,
}

/// Check keys repeat across trials. Match each current human reference once,
/// refusing mixed snapshots instead of turning stale rows into new reviews.
pub fn decisions<'a>(
    run: &'a Run,
    report: &'a Calibration,
) -> Result<Vec<Decision<'a>>, &'static str> {
    if report.target_id != run.target_id
        || report.run_id != run.id
        || report.assessment_digest != run.assessment.digest
        || !run.status.terminal()
    {
        return Err(STALE);
    }
    let mut latest = HashMap::new();
    for item in &report.references {
        let key = (item.key.as_str(), item.trial_id, item.attempt_id);
        if item.id.is_nil() || latest.insert(key, item).is_some() {
            return Err(STALE);
        }
    }
    let mut rows = vec![];
    for check in run.assessment.checks.iter().filter(|c| eligible(run, c)) {
        let attempt = check.attempt_id.ok_or(STALE)?;
        let reference = latest.remove(&(check.key.as_str(), check.trial_id, attempt));
        let subject = Subject {
            target: run.target_id,
            run: run.id,
            digest: run.assessment.digest.clone(),
            key: check.key.clone(),
            trial: check.trial_id,
            attempt,
            previous: reference.map(|item| item.id),
        };
        if reference.is_some_and(|item| !subject.matches(item)) {
            return Err(STALE);
        }
        rows.push(Decision {
            subject,
            check,
            reference,
        });
    }
    if !latest.is_empty() {
        return Err(STALE);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::State;

    fn sample() -> (Run, Calibration) {
        let mut run = Run {
            id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
            status: State::Finished,
            ..Default::default()
        };
        run.assessment.digest = "frozen".into();
        for verdict in [
            Verdict::Pass,
            Verdict::Fail,
            Verdict::Inconclusive,
            Verdict::Blocked,
            Verdict::Error,
        ] {
            run.assessment.checks.push(CheckResult {
                provisional: true,
                verdict,
                key: "shared-check".into(),
                trial_id: Uuid::new_v4(),
                attempt_id: Some(Uuid::new_v4()),
                ..Default::default()
            });
        }
        let check = &run.assessment.checks[1];
        let item = JudgeReference {
            id: Uuid::new_v4(),
            target_id: run.target_id,
            run_id: run.id,
            assessment_digest: run.assessment.digest.clone(),
            key: check.key.clone(),
            trial_id: check.trial_id,
            attempt_id: check.attempt_id.unwrap(),
            verdict: Verdict::Pass,
            ..Default::default()
        };
        let report = Calibration {
            target_id: run.target_id,
            run_id: run.id,
            assessment_digest: run.assessment.digest.clone(),
            references: vec![item],
            ..Default::default()
        };
        (run, report)
    }

    #[test]
    fn only_completed_provisional_decisions_are_reviewable_per_trial() {
        let (mut run, report) = sample();
        let rows = decisions(&run, &report).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].reference.is_none());
        assert_eq!(rows[1].subject.previous, Some(report.references[0].id));
        assert_eq!(rows[1].check.verdict, Verdict::Fail);
        assert!(rows[2].reference.is_none());
        run.assessment.checks[0].provisional = false;
        run.assessment.checks[2].attempt_id = None;
        assert_eq!(decisions(&run, &report).unwrap().len(), 1);
        run.status = State::Stopped;
        assert!(!eligible(&run, &run.assessment.checks[1]));
        assert!(decisions(&run, &report).is_err());
    }

    #[test]
    fn stale_assessments_foreign_references_and_duplicates_fail_closed() {
        let (run, report) = sample();
        let mut stale = report.clone();
        stale.assessment_digest.clear();
        assert!(decisions(&run, &stale).is_err());
        for change in [
            |r: &mut JudgeReference| r.key.clear(),
            |r: &mut JudgeReference| r.assessment_digest.clear(),
            |r: &mut JudgeReference| r.target_id = Uuid::new_v4(),
            |r: &mut JudgeReference| r.run_id = Uuid::new_v4(),
            |r: &mut JudgeReference| r.trial_id = Uuid::new_v4(),
            |r: &mut JudgeReference| r.attempt_id = Uuid::new_v4(),
        ] {
            let mut other = report.clone();
            change(&mut other.references[0]);
            assert!(decisions(&run, &other).is_err());
        }
        let mut duplicate = report;
        duplicate.references.push(duplicate.references[0].clone());
        assert!(decisions(&run, &duplicate).is_err());
    }
}
