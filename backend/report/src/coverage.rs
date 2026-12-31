use crate::{Counts, ReportMeta};
use airstrike_cases::Case;
use airstrike_executor::{AttemptResult, Campaign, Outcome::*, RunResult, VariantResult};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

/// The frozen plan supplies the denominator. A missing obligation cannot
/// disappear because the user ran only a subset of the selected tests.
#[derive(Debug)]
pub struct Coverage {
    pub counts: Counts,
    /// Every required obligation, with any remaining evidence gaps.
    pub obligations: BTreeMap<String, Vec<String>>,
}

pub(crate) fn checked(attempt: &AttemptResult) -> bool {
    attempt.started
        && attempt.checks.iter().any(|check| {
            check.required
                && !check.cleanup
                && check.actual.is_some()
                && matches!(check.outcome, Passed | Failed)
        })
}

fn complete(attempt: &AttemptResult) -> bool {
    checked(attempt)
        && matches!(attempt.outcome, Passed | Failed)
        && attempt
            .cleanup
            .is_none_or(|outcome| matches!(outcome, Passed | Failed))
        && attempt
            .checks
            .iter()
            .filter(|c| c.required)
            .all(|c| c.actual.is_some() && matches!(c.outcome, Passed | Failed))
}

impl Counts {
    pub(crate) fn record(&mut self, row: &VariantResult) -> Result<()> {
        self.selected += 1;
        self.attempts += row.attempts.len();
        self.started += usize::from(row.attempts.iter().any(|a| a.started));
        self.checked += usize::from(row.attempts.iter().any(checked));
        self.completed += usize::from(row.attempts.iter().any(complete));
        for attempt in &row.attempts {
            self.trials = self
                .trials
                .checked_add(attempt.trials)
                .context("Trial count overflow")?;
        }
        match row.outcome {
            Passed => self.passed += 1,
            Failed => self.failed += 1,
            Blocked => self.blocked += 1,
            Skipped => self.skipped += 1,
            Incomplete => self.incomplete += 1,
            Unverified => self.unverified += 1,
        }
        Ok(())
    }
}

/// Count the executor's verdicts once. Match the evidence to the release plan
/// separately. A review gap cannot turn a recorded pass into a failure.
pub fn coverage(meta: &ReportMeta, plan: &Campaign, run: &RunResult) -> Result<Coverage> {
    ensure!(
        plan.run_id == run.run_id
            && plan.source_revision == run.source_revision
            && plan.test_revision == run.test_revision,
        "Report inputs do not belong to this frozen run"
    );
    let mut assignments = BTreeMap::new();
    for item in &plan.selected {
        assignments.insert((&item.case_id, &item.variant_id), Vec::new());
    }
    let mut counts = Counts {
        discovered: run.discovered,
        collected: run.collected,
        cases: plan
            .selected
            .iter()
            .map(|s| &s.case_id)
            .collect::<BTreeSet<_>>()
            .len(),
        variants: assignments.len(),
        ..Default::default()
    };
    for row in &run.results {
        let rows = assignments
            .get_mut(&(&row.case_id, &row.variant_id))
            .context("Report contains an unselected variant")?;
        ensure!(
            !rows
                .iter()
                .any(|other: &&VariantResult| other.target == row.target),
            "Repeated target assignment in report"
        );
        rows.push(row);
        counts.record(row)?;
    }
    // The executor retains a row even when no eligible target could start.
    ensure!(
        assignments.values().all(|rows| !rows.is_empty()),
        "Missing assignment record"
    );

    let mut obligations: BTreeMap<_, _> = meta
        .required_obligations
        .iter()
        .map(|id| (id.clone(), Vec::new()))
        .collect();
    let cases: BTreeMap<_, _> = plan.cases.iter().map(|case| (&case.id, case)).collect();
    let unavailable: BTreeSet<_> = meta.unavailable.iter().map(String::as_str).collect();
    for (id, gaps) in &mut obligations {
        if let Some(reason) = meta.plan_gaps.get(id) {
            gaps.push(format!("Unresolved scope · {reason}"));
        }
        let Some(link) = meta.required_links.get(id) else {
            gaps.push("No frozen design link for this obligation".into());
            continue;
        };
        let Some(case) = cases.get(&link.case_id) else {
            gaps.push(format!("Missing case {} r{}", link.case_id, link.revision));
            continue;
        };
        if case.revision != link.revision || !case.obligation_ids.contains(id) {
            gaps.push(format!(
                "The link to {} r{} is stale",
                link.case_id, link.revision
            ));
        }
        if meta.accepted.get(&case.id) != Some(&case.revision) {
            gaps.push(format!("{} r{} is a draft", case.id, case.revision));
        }
        if link.variant_ids.is_empty() || link.check_ids.is_empty() {
            gaps.push("The design link needs both variants and checks".into());
        }
        for check in &link.check_ids {
            if !case
                .steps
                .iter()
                .filter(|step| !step.cleanup)
                .flat_map(|step| &step.checks)
                .any(|c| c.id == *check && c.required)
            {
                gaps.push(format!("{} lacks required behavior check {check}", case.id));
            }
        }
        for variant in &link.variant_ids {
            if !case.variants.iter().any(|v| v.id == *variant && v.required) {
                gaps.push(format!("{} lacks required variant {variant}", case.id));
                continue;
            }
            let Some(rows) = assignments.get(&(&case.id, variant)) else {
                gaps.push(format!("{} / {variant} was omitted", case.id));
                continue;
            };
            for row in rows {
                if let Some(reason) = missing_evidence(plan, case, row, &unavailable) {
                    gaps.push(format!(
                        "{} / {variant} · {} · {reason}",
                        case.id, row.target
                    ));
                }
            }
        }
    }
    counts.required_obligations = Some(obligations.len());
    counts.required_gaps = obligations.values().filter(|gaps| !gaps.is_empty()).count();
    Ok(Coverage {
        counts,
        obligations,
    })
}

// Check identity and completeness. Only the executor evaluates comparisons.
fn missing_evidence(
    plan: &Campaign,
    case: &Case,
    row: &VariantResult,
    unavailable: &BTreeSet<&str>,
) -> Option<String> {
    if row.outcome != Passed {
        return Some(if row.reason.is_empty() {
            format!("{:?}", row.outcome)
        } else {
            format!("{:?} · {}", row.outcome, row.reason)
        });
    }
    if case.revision != row.revision
        || !plan
            .targets
            .iter()
            .any(|t| t.id == row.target && t.build == row.build && !t.build.is_empty())
    {
        return Some("Design revision or target build differs".into());
    }
    let Some(attempt) = row
        .attempts
        .last()
        .filter(|a| a.outcome == Passed && a.cleanup.is_none_or(|o| o == Passed) && complete(a))
    else {
        return Some("No completed passing attempt".into());
    };
    // A prior attempt can lose a file without invalidating an independent retry.
    if let Some(path) = attempt
        .evidence
        .iter()
        .find(|p| unavailable.contains(p.as_str()))
    {
        return Some(format!("Evidence unavailable · {path}"));
    }
    let binding = plan.bindings.iter().find(|b| {
        b.case_id == case.id
            && b.revision == case.revision
            && b.variant_id == row.variant_id
            && b.profile_id == row.profile_id
            && b.native_id == row.native_id
            && !row.native_id.is_empty()
    });
    let mut behavior = false;
    for step in &case.steps {
        for check in step.checks.iter().filter(|c| c.required) {
            behavior |= !step.cleanup;
            let observed = attempt.checks.iter().any(|c| {
                c.step_id == step.id
                    && c.check_id == check.id
                    && c.cleanup == step.cleanup
                    && c.required
                    && c.outcome == Passed
                    && c.expected.is_some()
                    && c.actual.is_some()
                    && if check.manual_by.is_empty() {
                        attempt.native_outcome == Some(Passed)
                            && binding.is_some_and(|b| b.check_ids.contains(&check.id))
                    } else {
                        c.manual.is_some()
                    }
            });
            if !observed {
                return Some(format!(
                    "Missing binding or observation at {} / {}",
                    step.id, check.id
                ));
            }
        }
    }
    (!behavior).then(|| "No required behavior check".into())
}

#[cfg(test)]
pub(crate) fn sample() -> (ReportMeta, Campaign, RunResult) {
    use serde_json::{from_value, json};
    let meta = ReportMeta {
        product: "Writer".into(),
        scope: "Document permissions".into(),
        trigger: "Ada".into(),
        required_obligations: vec!["rename".into()],
        required_links: BTreeMap::from([(
            "rename".into(),
            crate::RequiredLink {
                case_id: "refusal".into(),
                revision: 3,
                variant_ids: vec!["viewer".into()],
                check_ids: vec!["status".into()],
            },
        )]),
        accepted: BTreeMap::from([("refusal".into(), 3)]),
        ..Default::default()
    };
    let plan = from_value(json!({
        "run_id":"R1", "source_revision":"source", "test_revision":"tests",
        "cases":[{"schema_version":1,"revision":3,"id":"refusal","title":"Refuse a rename",
          "suite_id":"documents","obligation_ids":["rename"], "operation":"rename",
          "variants":[{"id":"viewer"}],
          "steps":[{"id":"save","checks":[{"id":"status","expected":403,"comparison":"eq"}]}]}],
        "selected":[{"case_id":"refusal","variant_id":"viewer"}],
        "profiles":[{"schema_version":1,"id":"service","runner":"pytest"}],
        "bindings":[{"case_id":"refusal","revision":3,"variant_id":"viewer","native_id":"test_rename",
          "profile_id":"service","check_ids":["status"]}],
        "targets":[airstrike_executor::Target::local("b3")],"limits":{}
    })).unwrap();
    let run = serde_json::from_str(r##"{
        "run_id":"R1", "source_revision":"source", "test_revision":"tests","state":"completed",
        "issues":[], "unknown":[], "events":[], "discovered":2,"collected":1,"elapsed_ms":12,"runner_ms":10,
        "results":[{"case_id":"refusal","revision":3,"variant_id":"viewer","target":"local","build":"b3",
          "profile_id":"service","native_id":"test_rename","outcome":"passed","reason":"",
          "attempts":[{"attempt":1,"native_attempt":1,"started":true,"outcome":"passed","native_outcome":"passed",
            "reason":"","cleanup":"passed","trials":0,"duration_ms":10,"evidence":["tmp/a #1.xml"],
            "checks":[{"step_id":"save","check_id":"status","required":true,"cleanup":false,"manual_by":"",
              "expected":403,"actual":403,"comparison":"eq","outcome":"passed","reason":""}]}]}]
    }"##).unwrap();
    (meta, plan, run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_zero_obligations_from_zero_missing_results() {
        let (mut meta, plan, run) = sample();
        let counts = coverage(&meta, &plan, &run).unwrap().counts;
        assert_eq!(
            (counts.required_gaps, counts.required_obligations),
            (0, Some(1))
        );
        meta.required_obligations.clear();
        let empty = coverage(&meta, &plan, &run).unwrap().counts;
        assert_eq!(
            (empty.required_gaps, empty.required_obligations),
            (0, Some(0))
        );
        let mut old = serde_json::to_value(empty).unwrap();
        old.as_object_mut().unwrap().remove("required_obligations");
        assert_eq!(
            serde_json::from_value::<Counts>(old)
                .unwrap()
                .required_obligations,
            None
        );
    }

    #[test]
    fn release_evidence_matches_revision_binding_and_build() {
        let (mut meta, mut plan, mut run) = sample();
        assert_eq!(
            coverage(&meta, &plan, &run).unwrap().counts.required_gaps,
            0
        );
        meta.required_obligations.push("share".into());
        assert_eq!(
            coverage(&meta, &plan, &run).unwrap().counts.required_gaps,
            1
        );
        for change in ["target", "acceptance", "check", "native"] {
            let (mut review, mut campaign, mut result) = sample();
            match change {
                "target" => result.results[0].build = "b2".into(),
                "acceptance" => {
                    review.accepted.insert("refusal".into(), 2);
                }
                "check" => campaign.bindings[0].check_ids.clear(),
                _ => result.results[0].native_id = "other".into(),
            }
            let counts = coverage(&review, &campaign, &result).unwrap().counts;
            assert_eq!((counts.required_gaps, counts.passed), (1, 1));
        }
        plan.selected.clear();
        run.results.clear();
        let counts = coverage(&meta, &plan, &run).unwrap().counts;
        assert_eq!(
            (counts.required_gaps, counts.passed, counts.selected),
            (2, 0, 0)
        );
    }

    #[test]
    fn unavailable_evidence_only_withholds_credit_for_the_affected_passing_attempt() {
        let (mut meta, mut plan, mut run) = sample();
        let mut second = plan.cases[0].clone();
        second.id = "second".into();
        second.obligation_ids = vec!["other".into()];
        plan.cases.push(second);
        let mut selected = plan.selected[0].clone();
        selected.case_id = "second".into();
        plan.selected.push(selected);
        let mut binding = plan.bindings[0].clone();
        binding.case_id = "second".into();
        binding.native_id = "test_other".into();
        plan.bindings.push(binding);
        let mut second = run.results[0].clone();
        second.case_id = "second".into();
        second.native_id = "test_other".into();
        second.attempts[0].evidence = vec!["invocation-2/events.jsonl".into()];
        run.results.push(second);
        let mut link = meta.required_links["rename"].clone();
        link.case_id = "second".into();
        meta.required_links.insert("other".into(), link);
        meta.required_obligations.push("other".into());
        meta.accepted.insert("second".into(), 3);

        meta.unavailable = vec!["tmp/a #1.xml".into(), "log.md".into()];
        let result = coverage(&meta, &plan, &run).unwrap();
        assert_eq!(result.counts.passed, 2);
        assert_eq!(result.counts.required_gaps, 1);
        assert!(result.obligations["rename"][0].contains("tmp/a #1.xml"));
        assert!(result.obligations["other"].is_empty());

        let mut retry = run.results[0].attempts[0].clone();
        retry.attempt = 2;
        retry.evidence = vec!["invocation-3/events.jsonl".into()];
        run.results[0].attempts.push(retry);
        assert_eq!(
            coverage(&meta, &plan, &run).unwrap().counts.required_gaps,
            0
        );
    }

    #[test]
    fn a_manual_observation_does_not_depend_on_unrelated_worker_files() {
        let (mut meta, mut plan, mut run) = sample();
        meta.unavailable = vec!["invocation-1/events.jsonl".into()];
        plan.bindings.clear();
        plan.cases[0].steps[0].checks[0].manual_by = "Editor".into();
        let row = &mut run.results[0];
        row.native_id.clear();
        row.profile_id.clear();
        let attempt = &mut row.attempts[0];
        attempt.native_outcome = None;
        attempt.evidence.clear();
        let check = &mut attempt.checks[0];
        check.manual_by = "Editor".into();
        check.manual = Some(
            serde_json::from_value(serde_json::json!({
                "case_id":"refusal","revision":3,"variant_id":"viewer","target":"local","attempt":1,
                "check_id":"status","observer":"Ari","time":"2026-06-01T12:00:00Z",
                "action":"Read status","actual":403,"evidence":"The server displayed 403."
            }))
            .unwrap(),
        );
        assert_eq!(
            coverage(&meta, &plan, &run).unwrap().counts.required_gaps,
            0
        );
    }

    #[test]
    fn distinguish_attempts_variants_and_unfinished_cleanup() {
        let (meta, mut plan, mut run) = sample();
        let mut extra = run.results[0].clone();
        extra.target = "second".into();
        extra.outcome = Failed;
        let attempt = &mut extra.attempts[0];
        attempt.trials = 10;
        attempt.cleanup = Some(Incomplete);
        attempt.outcome = Failed;
        let mut retry = attempt.clone();
        retry.attempt = 2;
        extra.attempts.push(retry);
        run.results.push(extra);
        let counts = coverage(&meta, &plan, &run).unwrap().counts;
        assert_eq!((counts.cases, counts.variants, counts.selected), (1, 1, 2));
        assert_eq!(
            (
                counts.attempts,
                counts.started,
                counts.checked,
                counts.completed
            ),
            (3, 2, 2, 1)
        );
        assert_eq!(
            (
                counts.trials,
                counts.failed,
                counts.passed,
                counts.required_gaps
            ),
            (20, 1, 1, 1)
        );
        plan.test_revision = "later".into();
        assert!(coverage(&meta, &plan, &run).is_err());
    }
}
