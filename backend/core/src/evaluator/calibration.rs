//! Human references describe a selected sample of Judge decisions. They are
//! deliberately outside assessment, planning, replay and pass/fail policy.

use airstrike_model::*;
use std::collections::{BTreeMap, HashMap};

#[cfg(test)]
mod tests;

fn decision(verdict: Verdict) -> bool {
    matches!(
        verdict,
        Verdict::Pass | Verdict::Fail | Verdict::Inconclusive
    )
}

fn eligible(check: &CheckResult) -> bool {
    check.provisional && decision(check.verdict) && check.attempt_id.is_some()
}

/// Validate selection against the actual accepted check, including the
/// attempt. Trials of a single case deliberately share one planned check key.
pub fn validate_reference(run: &Run, input: &ReferenceInput) -> Result<(), String> {
    if !run.status.terminal() || run.assessment.digest != input.assessment_digest {
        return Err("Select a completed Run and its current assessment".into());
    }
    if !decision(input.verdict) {
        return Err("Choose pass, fail or inconclusive as the human reference".into());
    }
    if input.reason.trim().is_empty() || input.reason.len() > 1024 || input.reason.contains('\0') {
        return Err("Explain the reference judgment in up to 1024 bytes".into());
    }
    if !run.assessment.checks.iter().any(|check| {
        eligible(check)
            && check.key == input.key
            && check.trial_id == input.trial_id
            && check.attempt_id == Some(input.attempt_id)
    }) {
        return Err("Select a provisional Judge decision for this trial and attempt".into());
    }
    Ok(())
}

fn record(group: &mut CalibrationGroup, judgment: Verdict, reference: Verdict) {
    group.reviewed += 1;
    match reference {
        Verdict::Pass => group.reference_pass += 1,
        Verdict::Fail => group.reference_fail += 1,
        _ => {
            group.reference_inconclusive += 1;
            return;
        }
    }
    match judgment {
        Verdict::Inconclusive => group.reviewed_abstentions += 1,
        v if v == reference => group.agreements += 1,
        Verdict::Pass => group.false_accepts += 1,
        _ => group.false_rejects += 1,
    }
}

/// Compare only the latest human reference per accepted trial. A group's
/// false-accept denominator is reference_fail, and false-reject is divided
/// by reference_pass. Neither includes undecided human judgments.
pub fn calibration(run: &Run, references: Vec<JudgeReference>) -> Result<Calibration, String> {
    if !run.status.terminal() {
        return Err("Wait for the Run to finish before reviewing Judge decisions".into());
    }
    super::replay(run)?;
    let mut heads = HashMap::new();
    for reference in &references {
        let key = (
            reference.key.as_str(),
            reference.trial_id,
            reference.attempt_id,
        );
        if reference.target_id != run.target_id
            || reference.run_id != run.id
            || reference.assessment_digest != run.assessment.digest
            || !decision(reference.verdict)
            || heads.insert(key, reference.verdict).is_some()
        {
            return Err("Unexpected or duplicate reference in this assessment".into());
        }
    }
    let definition = &run.plan.definition;
    let matchers: HashMap<_, _> = definition
        .behaviors
        .iter()
        .filter(|b| b.check.field == Field::Grade)
        .map(|b| (b.key.as_str(), &b.check))
        .collect();
    let mut groups = BTreeMap::new();
    for check in &run.assessment.checks {
        let Some(matcher) = matchers.get(check.behavior.as_str()) else {
            continue;
        };
        let group = match groups.entry(&check.behavior) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let agent = definition
                    .agents
                    .iter()
                    .find(|a| a.key == matcher.judge && a.role == AgentRole::Judge)
                    .ok_or("The frozen plan is missing a Judge")?;
                entry.insert(CalibrationGroup {
                    behavior: check.behavior.clone(),
                    judge: matcher.judge.clone(),
                    provider: agent.provider,
                    model: agent.model.clone(),
                    effort: agent.effort.clone(),
                    rubric_digest: digest(&matcher.rubric),
                    ..Default::default()
                })
            }
        };
        let Some(attempt) = check.attempt_id.filter(|_| eligible(check)) else {
            group.unavailable += 1;
            continue;
        };
        group.eligible += 1;
        group.abstentions += u32::from(check.verdict == Verdict::Inconclusive);
        if let Some(reference) = heads.remove(&(check.key.as_str(), check.trial_id, attempt)) {
            record(group, check.verdict, reference);
        }
    }
    if !heads.is_empty() {
        return Err("A reference does not match a recorded Judge decision".into());
    }
    Ok(Calibration {
        target_id: run.target_id,
        run_id: run.id,
        assessment_digest: run.assessment.digest.clone(),
        references,
        groups: groups.into_values().collect(),
    })
}
