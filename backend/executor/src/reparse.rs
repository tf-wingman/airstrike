//! Reinterpret authenticated native output without dispatch, leases or a writable
//! checkpoint. The server stores the returned generation alongside the original.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_sandbox::{encode_screenshot, is_screenshot};
use anyhow::{Context, Result, ensure};

use crate::{
    Campaign, Outcome, RunResult, VariantResult,
    checkpoint::State,
    plan::{Member, Phase},
    worker::Receipt,
};

/// Bump when a native parser or its interpretation of recorded evidence changes.
pub const PARSER_REVISION: &str = "native-v4";

struct Invocation<'a> {
    batch: usize,
    members: Vec<Member>,
    files: &'a [String],
    images: BTreeSet<&'a str>,
}

fn identity(row: &VariantResult) -> (&str, u32, &str, &str, &str, &str, &str) {
    (
        &row.case_id,
        row.revision,
        &row.variant_id,
        &row.target,
        &row.build,
        &row.profile_id,
        &row.native_id,
    )
}

fn receipt(
    serial: u64,
    files: &[String],
    images: &BTreeSet<&str>,
    max_bytes: usize,
    read: &mut impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Receipt> {
    let path = |name: &str| format!("invocation-{serial}/{name}");
    let manifest = read(&path("process.json"))?;
    ensure!(
        manifest.len() <= 1024 * 1024,
        "Invalid process manifest size"
    );
    let mut receipt: Receipt = serde_json::from_slice(&manifest)?;
    let process = &receipt.process;
    ensure!(
        process.stdout.is_empty()
            && process.stderr.is_empty()
            && process.files.iter().all(|(name, text)| {
                (matches!(name.as_str(), "junit.xml" | "events.jsonl")
                    || images.contains(name.as_str()))
                    && text.is_empty()
            })
            && images.iter().all(|name| process.files.contains_key(*name))
            && receipt.paths(serial) == files,
        "Native evidence differs from the recorded manifest"
    );
    let mut content = |name: &str| -> Result<String> {
        let bytes = read(&path(name))?;
        ensure!(
            bytes.len() <= max_bytes,
            "Evidence exceeds the frozen output limit"
        );
        if is_screenshot(name) {
            encode_screenshot(&bytes, max_bytes)
        } else {
            Ok(String::from_utf8(bytes)?)
        }
    };
    receipt.process.stdout = content("stdout.log")?;
    receipt.process.stderr = content("stderr.log")?;
    for (name, bytes) in &mut receipt.process.files {
        *bytes = content(name)?;
    }
    Ok(receipt)
}

/// A corrected parser cannot decide that a worker released its resources, or
/// move an authenticated judgment to a different attempt.
fn preserve(
    row: &mut VariantResult,
    previous: &VariantResult,
    case: &airstrike_cases::Case,
) -> Result<()> {
    for old in &previous.attempts {
        let matches = |attempt: &crate::AttemptResult| {
            attempt.evidence == old.evidence && attempt.native_attempt == old.native_attempt
        };
        for manual in old.checks.iter().filter_map(|c| c.manual.as_ref()) {
            ensure!(
                row.attempts
                    .iter()
                    .any(|a| a.attempt == old.attempt && matches(a)),
                "A manual observation cannot move to a different native attempt"
            );
            row.observe(case, manual.clone())?;
        }
        if let Some(cleanup) = old.cleanup {
            let matching = row.attempts.iter_mut().find(|a| matches(a));
            if let Some(attempt) = matching {
                if attempt.cleanup.is_none_or(|o| o == Outcome::Passed) {
                    attempt.cleanup = Some(cleanup);
                }
                if cleanup != Outcome::Passed && attempt.outcome == Outcome::Passed {
                    attempt.outcome = Outcome::Incomplete;
                    attempt.reason = "Required cleanup is unconfirmed".into();
                }
            } else {
                ensure!(
                    cleanup == Outcome::Passed,
                    "Cannot detach an unresolved cleanup"
                );
            }
        }
    }
    row.refresh();
    // A later collection failure or stop can change a row without producing
    // another native attempt. Retain that disposition unless a failure surfaced.
    if row.outcome != Outcome::Failed
        && previous.outcome != Outcome::Failed
        && previous
            .attempts
            .last()
            .is_some_and(|a| a.outcome != previous.outcome)
    {
        row.outcome = previous.outcome;
        row.reason.clone_from(&previous.reason);
    }
    Ok(())
}

/// Parse the exact native invocations referenced by a terminal report. Supply
/// the original frozen campaign and a reader that verifies each file against
/// the digest recorded for this project and run. Missing inputs fail closed.
/// The caller stamps the interpretation time and parser revision separately.
pub fn reinterpret(
    campaign: &Campaign,
    current: &RunResult,
    mut read: impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<RunResult> {
    let (mut run, batches) = campaign.prepare()?;
    // The original result already contains selection omissions. Only replace
    // the diagnostics derived from the saved native execution receipts.
    run.issues.clear();
    ensure!(
        current.terminal()
            && current.run_id == run.run_id
            && current.test_revision == run.test_revision
            && current.source_revision == run.source_revision
            && current.results.len() == run.results.len(),
        "Expected a terminal result for this campaign"
    );

    let mut prior: BTreeMap<_, _> = current
        .results
        .iter()
        .enumerate()
        .map(|(i, r)| (identity(r), i))
        .collect();
    let permitted: BTreeMap<_, _> = batches
        .iter()
        .enumerate()
        .flat_map(|(i, b)| b.members.iter().map(move |m| (m.row, (i, *m))))
        .collect();
    let mut invocations = BTreeMap::<u64, Invocation>::new();
    let mut rows = Vec::new();
    for (index, row) in run.results.iter().enumerate() {
        let original = prior
            .remove(&identity(row))
            .context("Assignment differs from the frozen selection")?;
        let mut last = 0;
        for (offset, attempt) in current.results[original].attempts.iter().enumerate() {
            if attempt.evidence.is_empty() && row.native_id.is_empty() {
                continue;
            }
            let (batch, member) = *permitted
                .get(&index)
                .context("Unauthorized native assignment")?;
            let serial = attempt
                .evidence
                .first()
                .and_then(|p| p.strip_prefix("invocation-"))
                .and_then(|p| p.strip_suffix("/process.json"))
                .and_then(|s| s.parse::<u64>().ok())
                .context("Missing native receipt")?;
            ensure!(
                serial > 0
                    && serial >= last
                    && attempt.attempt as usize == offset + 1
                    && attempt.evidence[0] == format!("invocation-{serial}/process.json"),
                "Invalid invocation or attempt order"
            );
            let (files, image) = match attempt.evidence.split_last() {
                Some((last, files)) if last.ends_with(".png") => (files, Some(last)),
                _ => (attempt.evidence.as_slice(), None),
            };
            let group = invocations.entry(serial).or_insert_with(|| Invocation {
                batch,
                members: Vec::new(),
                files,
                images: BTreeSet::new(),
            });
            ensure!(
                group.batch == batch && group.files == files,
                "An invocation cannot span different profiles, targets or files"
            );
            if last != serial {
                group.members.push(member);
                last = serial;
            }
            if let Some(image) = image {
                let name = image
                    .strip_prefix(&format!("invocation-{serial}/"))
                    .context("Screenshot belongs to another invocation")?;
                ensure!(
                    attempt.native_outcome == Some(Outcome::Failed)
                        && is_screenshot(name)
                        && name
                            == format!(
                                "screenshot-{}-{}.png",
                                group.members.len(),
                                attempt.native_attempt
                            )
                        && group.images.insert(name),
                    "Screenshot does not belong to this failed attempt"
                );
            }
        }
        if last != 0 {
            rows.push((index, original, permitted[&index].1.case));
        }
    }
    ensure!(!invocations.is_empty(), "No native receipts to reinterpret");
    let mut state = State {
        run,
        batches,
        leases: Default::default(),
        serial: 0,
    };
    let mut output = current.clone();
    for (serial, inv) in invocations {
        let batch = &mut state.batches[inv.batch];
        let prefix = format!(
            "{} / {} / Execute / ",
            campaign.targets[batch.target].id, campaign.profiles[batch.profile].id
        );
        output.issues.retain(|issue| !issue.starts_with(&prefix));
        batch.active = Some(serial);
        batch.phase = Phase::Execute;
        batch.remaining = inv.members;
        if !inv.images.is_empty() {
            let allowed = campaign.profiles[batch.profile].screenshots(&batch.ids(campaign));
            ensure!(
                inv.images
                    .iter()
                    .all(|name| allowed.iter().any(|slot| slot == name)),
                "Screenshot outside the authorized selection"
            );
        }
        let receipt = receipt(
            serial,
            inv.files,
            &inv.images,
            campaign.limits.max_bytes,
            &mut read,
        )?;
        state.receive(campaign, inv.batch, receipt)?;
    }
    // Collection, time, events and the actual number of dispatches stay fixed.
    output.issues.extend(state.run.issues);
    output.unknown = state.run.unknown;
    for (index, original, case) in rows {
        let row = &mut state.run.results[index];
        preserve(row, &current.results[original], &campaign.cases[case])?;
        std::mem::swap(row, &mut output.results[original]);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Outcome::{Failed, Incomplete, Passed, Unverified},
        Workspace,
        fixture::{campaign, observation},
    };
    use serde_json::json;
    use std::{fs, path::PathBuf};

    type Files = BTreeMap<String, Vec<u8>>;

    /// A previous parser missed the JUnit verdict. Keep real persisted worker
    /// output and its unresolved attempts, then discard the entire workspace.
    fn sample(c: &Campaign, replies: &[u16]) -> Result<(RunResult, Files)> {
        let dir = tempfile::tempdir()?;
        let ws = Workspace::new(PathBuf::new(), None, dir.path().into());
        let (mut run, batches) = c.prepare()?;
        run.state = "completed".into();
        run.runner_ms = 17;
        run.issues
            .push("local / api / Execute / exit code 0. No native result".into());
        let mut saved = BTreeMap::new();
        for (i, reply) in replies.iter().enumerate() {
            let serial = 2 * (i as u64 + 1);
            let event = json!({"native_id":"test_api.py::test_rename", "step_id":"request",
                "check_id":"status", "actual":reply, "outcome":"passed"});
            let mut receipt = Receipt {
                elapsed_ms: 10,
                process: airstrike_sandbox::Outcome {
                    code: Some(0),
                    files: BTreeMap::from([
                        ("junit.xml".into(), r#"<testsuite><testcase classname="test_api" name="test_rename"/></testsuite>"#.into()),
                        ("events.jsonl".into(), event.to_string()),
                    ]),
                    ..Default::default()
                },
            };
            receipt.persist(&ws, serial, c, &batches[0])?;
            let paths = receipt.paths(serial);
            for file in &paths {
                saved.insert(file.clone(), fs::read(ws.output.join(file))?);
            }
            for m in batches.iter().flat_map(|batch| &batch.members) {
                run.results[m.row].record(
                    &c.cases[m.case],
                    Some(&c.bindings[m.binding]),
                    None,
                    &paths,
                )?;
            }
        }
        Ok((run, saved))
    }

    #[test]
    fn deterministic_correction_keeps_the_first_failure_and_all_previous_evidence() -> Result<()> {
        let c = campaign();
        let (mut old, files) = sample(&c, &[401, 403])?;
        old.issues
            .push("Resource cleanup still needs review".into());
        let original = old.clone();
        let parse = || reinterpret(&c, &old, |name| Ok(files[name].clone()));
        let corrected = parse()?;
        assert_eq!(corrected, parse()?);
        assert_eq!(old, original);
        assert_eq!(old.results[0].outcome, Unverified);
        let row = &corrected.results[0];
        assert_eq!(row.outcome, Failed);
        assert_eq!(row.attempts[0].checks[0].actual, Some(json!(401)));
        assert_eq!(row.attempts[1].outcome, Passed);
        assert_eq!(corrected.runner_ms, old.runner_ms);
        assert_eq!(corrected.issues, ["Resource cleanup still needs review"]);
        Ok(())
    }

    fn add_second_variant(c: &mut Campaign) {
        let mut second = c.cases[0].variants[0].clone();
        second.id = "second".into();
        c.cases[0].variants.push(second);
        c.selected.push(crate::Selection {
            variant_id: "second".into(),
            ..c.selected[0].clone()
        });
        c.bindings.push(crate::Binding {
            variant_id: "second".into(),
            native_id: "test_api.py::test_other".into(),
            ..c.bindings[0].clone()
        });
    }

    #[test]
    fn previous_native_pass_needs_a_normal_session_exit() -> Result<()> {
        let mut c = campaign();
        add_second_variant(&mut c);
        let (initial, mut files) = sample(&c, &[403])?;
        files.insert(
            "invocation-2/junit.xml".into(),
            br#"<testsuite>
                <testcase classname="test_api" name="test_rename"/>
                <testcase classname="test_api" name="test_other"><failure/></testcase>
            </testsuite>"#
                .to_vec(),
        );
        let path = "invocation-2/process.json";
        let mut receipt: Receipt = serde_json::from_slice(&files[path])?;
        // A failed sibling explains pytest exit 1. The old parser also
        // retained this pass if the session ended before cleanup.
        receipt.process.code = Some(1);
        files.insert(path.into(), serde_json::to_vec(&receipt)?);
        let mut prior = reinterpret(&c, &initial, |p| Ok(files[p].clone()))?;
        assert_eq!(prior.results[0].outcome, Failed);
        assert_eq!(prior.results[1].outcome, Passed);
        prior.results[1].attempts[0].cleanup = Some(Passed);

        for (code, timed_out, cancelled) in [
            (None, false, false),
            (Some(1), true, false),
            (Some(0), false, true),
            (Some(3), false, false),
        ] {
            receipt.process.code = code;
            receipt.process.timed_out = timed_out;
            receipt.process.cancelled = cancelled;
            files.insert(path.into(), serde_json::to_vec(&receipt)?);
            let corrected = reinterpret(&c, &prior, |p| Ok(files[p].clone()))?;
            assert_eq!(corrected.results[0].outcome, Failed);
            assert_eq!(corrected.results[1].outcome, Incomplete);
            for row in &corrected.results {
                assert_eq!(row.attempts[0].cleanup, Some(Incomplete));
            }
        }
        assert_eq!(prior.results[1].outcome, Passed);
        Ok(())
    }

    #[test]
    fn aggregate_target_exclusions_once_without_adding_failed_assignments() -> Result<()> {
        let mut c = campaign();
        c.targets.push(crate::Target {
            id: "other".into(),
            ..c.targets[0].clone()
        });
        c.profiles[0].targets.push("local".into());
        let (old, files) = sample(&c, &[403])?;
        assert_eq!(old.results.len(), 1);
        let corrected = reinterpret(&c, &old, |p| Ok(files[p].clone()))?;
        assert_eq!(
            corrected.issues,
            ["Profile api excludes target other for 1 selected variant."]
        );
        assert_eq!(corrected.results[0].outcome, Passed);
        add_second_variant(&mut c);
        let (both, _) = c.prepare()?;
        assert_eq!(both.results.len(), 2);
        assert_eq!(
            both.issues,
            ["Profile api excludes target other for 2 selected variants."]
        );
        c.targets.remove(0);
        let blocked = c.prepare()?.0;
        assert!(
            blocked
                .results
                .iter()
                .all(|row| row.outcome == Outcome::Blocked)
        );
        assert!(blocked.issues.is_empty());
        Ok(())
    }

    #[test]
    fn one_receipt_is_read_once_and_results_bind_by_native_id() -> Result<()> {
        let mut c = campaign();
        add_second_variant(&mut c);
        let (mut old, mut files) = sample(&c, &[403])?;
        old.results.reverse();
        let corrected = reinterpret(&c, &old, |p| files.remove(p).context("repeated read"))?;
        assert!(files.is_empty());
        for row in corrected.results {
            assert_eq!(
                row.outcome,
                if row.variant_id == "viewer" {
                    Passed
                } else {
                    Unverified
                }
            );
        }
        Ok(())
    }

    #[test]
    fn manual_observations_and_unresolved_cleanup_survive_reinterpretation() -> Result<()> {
        let mut c = campaign();
        let mut human = c.cases[0].steps[1].checks[0].clone();
        human.id = "review".into();
        human.manual_by = "reviewer".into();
        c.cases[0].steps[1].checks.push(human);
        let (old, files) = sample(&c, &[403])?;
        let mut reviewed = reinterpret(&c, &old, |p| Ok(files[p].clone()))?;
        let row = &mut reviewed.results[0];
        let mut manual = observation();
        manual.check_id = "review".into();
        row.observe(&c.cases[0], manual.clone())?;
        assert_eq!(row.outcome, Passed);
        row.attempts[0].cleanup = Some(Incomplete);
        row.attempts[0].outcome = Incomplete;
        row.refresh();
        let corrected = reinterpret(&c, &reviewed, |p| Ok(files[p].clone()))?;
        assert_eq!(corrected.results[0].outcome, Incomplete);
        assert_eq!(
            corrected.results[0].attempts[0].checks[1].manual,
            Some(manual)
        );
        Ok(())
    }

    #[test]
    fn only_frozen_execution_receipts_can_be_reinterpreted() -> Result<()> {
        let mut c = campaign();
        let (mut old, mut files) = sample(&c, &[403])?;
        files.remove("invocation-2/events.jsonl");
        assert!(reinterpret(&c, &old, |p| files.get(p).cloned().context("missing file")).is_err());
        assert!(reinterpret(&c, &old, |_| anyhow::bail!("digest mismatch")).is_err());
        let denied = |_: &str| -> Result<Vec<u8>> { panic!("unauthorized read") };
        old.results[0].attempts[0].evidence[0] = "../process.json".into();
        assert!(reinterpret(&c, &old, denied).is_err());
        let (mut old, _) = sample(&c, &[403])?;
        old.results[0].revision += 1;
        assert!(reinterpret(&c, &old, denied).is_err());
        c.targets.push(crate::Target {
            id: "remote".into(),
            ..c.targets[0].clone()
        });
        let (mixed, _) = sample(&c, &[403])?;
        assert!(reinterpret(&c, &mixed, denied).is_err());
        Ok(())
    }
}
