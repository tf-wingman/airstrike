//! Resolve the frozen selection once. A batch shares setup within one target
//! and profile. Only selected variants may contribute native test identities.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{Campaign, Outcome::*, RunProfile, RunResult, Selection, Target, VariantResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Phase {
    Collect,
    Execute,
    Done,
}

/// Indices address the frozen campaign and result. Native results always bind
/// by identity. A retry can remove work from a batch but cannot add a member.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Member {
    pub row: usize,
    pub case: usize,
    pub binding: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Batch {
    pub target: usize,
    pub profile: usize,
    pub members: Vec<Member>,
    pub remaining: Vec<Member>,
    pub phase: Phase,
    pub active: Option<u64>,
    pub discovered: usize,
    pub collected: BTreeSet<usize>,
    pub held: bool,
}

impl Batch {
    pub fn new(target: usize, profile: usize) -> Self {
        Self {
            target,
            profile,
            members: vec![],
            remaining: vec![],
            phase: Phase::Collect,
            active: None,
            discovered: 0,
            collected: BTreeSet::new(),
            held: false,
        }
    }

    pub fn ids(&self, campaign: &Campaign) -> Vec<String> {
        self.remaining
            .iter()
            .map(|m| campaign.bindings[m.binding].native_id.clone())
            .collect()
    }

    /// A later manual observation may resolve a case's cleanup checks.
    /// Worker holds and unresolved earlier attempts still prevent reuse.
    pub fn held(&self, run: &RunResult) -> bool {
        self.held
            || self.members.iter().any(|m| {
                run.results[m.row]
                    .attempts
                    .iter()
                    .any(|a| a.cleanup.is_some_and(|o| o != Passed))
            })
    }

    /// False means wait for an earlier batch. A missing or failed prerequisite
    /// blocks this batch. Unrelated batches can still run.
    pub fn ready(&self, campaign: &Campaign, batches: &[Self], run: &RunResult) -> Result<bool> {
        let profile = &campaign.profiles[self.profile];
        for id in &profile.depends_on {
            let parent = batches.iter().find(|other| {
                other.target == self.target && campaign.profiles[other.profile].id == *id
            });
            let Some(parent) = parent else {
                anyhow::bail!("Prerequisite {id} is missing or outside the selection");
            };
            if parent.phase != Phase::Done {
                return Ok(false);
            }
            ensure!(
                !parent.held(run)
                    && run
                        .results
                        .iter()
                        .filter(|row| row.target == campaign.targets[self.target].id
                            && row.profile_id == *id)
                        .all(|row| row.outcome == Passed),
                "Prerequisite {id} did not pass"
            );
        }
        for other in batches
            .iter()
            .filter(|b| b.target == self.target && b.profile != self.profile)
        {
            for id in &campaign.profiles[other.profile].resources {
                if profile.resources.contains(id) {
                    ensure!(!other.held(run), "Resource {id} needs cleanup review");
                    if other.active.is_some() || other.phase == Phase::Execute {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }

    pub fn finish(&mut self, run: &mut RunResult, outcome: crate::Outcome, reason: &str) {
        for member in &self.remaining {
            let row = &mut run.results[member.row];
            if row.outcome != Failed {
                row.outcome = outcome;
                row.reason = reason.into();
            }
        }
        self.remaining.clear();
        self.active = None;
        self.phase = Phase::Done;
    }
}

fn applies(profile: &RunProfile, target: &Target) -> bool {
    profile.targets.is_empty() || profile.targets.contains(&target.id)
}

pub(crate) fn authorize(profile: &RunProfile, target: &Target) -> Result<()> {
    profile.validate()?;
    ensure!(
        !target.build.trim().is_empty(),
        "Target has no build identity"
    );
    ensure!(
        applies(profile, target),
        "Profile does not select this target"
    );
    ensure!(
        target.runners.contains(&profile.runner),
        "Runner is not allowed on this target"
    );
    for id in &profile.prerequisites {
        ensure!(target.capabilities.contains(id), "Missing capability {id}");
    }
    for id in &profile.resources {
        ensure!(
            target.resources.contains(id),
            "Resource {id} is outside the assignment"
        );
        ensure!(
            target.id == "local",
            "Persistent resource {id} requires a local target"
        );
    }
    Ok(())
}

impl Campaign {
    pub(crate) fn prepare(&self) -> Result<(RunResult, Vec<Batch>)> {
        ensure!(
            !self.run_id.is_empty() && !self.test_revision.is_empty(),
            "Missing run or test revision"
        );
        ensure!(self.limits.parallel > 0, "Missing parallelism budget");
        ensure!(
            (1..=64 * 1024 * 1024).contains(&self.limits.max_bytes),
            "Invalid output byte limit"
        );
        let mut run = RunResult {
            run_id: self.run_id.clone(),
            source_revision: self.source_revision.clone(),
            test_revision: self.test_revision.clone(),
            state: "running".into(),
            results: vec![],
            issues: vec![],
            unknown: vec![],
            events: vec![],
            discovered: 0,
            collected: 0,
            elapsed_ms: 0,
            runner_ms: 0,
        };
        let mut grouped = BTreeMap::new();
        let mut targets = BTreeSet::new();
        for target in &self.targets {
            ensure!(
                !target.id.trim().is_empty() && targets.insert(&target.id),
                "Invalid or duplicate target ID"
            );
        }
        let cases: BTreeMap<_, _> = self
            .cases
            .iter()
            .enumerate()
            .map(|(i, c)| (&c.id, i))
            .collect();
        let profiles: BTreeMap<_, _> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (&p.id, i))
            .collect();
        ensure!(cases.len() == self.cases.len(), "Duplicate case ID");
        ensure!(
            profiles.len() == self.profiles.len(),
            "Duplicate profile ID"
        );
        let mut bindings = BTreeMap::<_, Vec<usize>>::new();
        let mut identities = BTreeMap::<_, usize>::new();
        for (index, b) in self.bindings.iter().enumerate() {
            if !cases
                .get(&b.case_id)
                .is_some_and(|&i| self.cases[i].revision == b.revision)
            {
                continue; // earlier designs may retain their own code and bindings
            }
            bindings
                .entry((&b.case_id, &b.variant_id))
                .or_default()
                .push(index);
            *identities.entry((&b.profile_id, &b.native_id)).or_default() += 1;
        }
        let selection: BTreeSet<_> = self.selected.iter().collect();
        ensure!(
            selection.len() == self.selected.len(),
            "Duplicate selected variant"
        );
        if selection.is_empty() {
            run.issues
                .push("Empty selection. No behavior verified.".into());
        }
        let mut exclusions = BTreeMap::new();
        for selected in selection {
            let case = cases.get(&selected.case_id).copied();
            let revision = case.map_or(0, |i| self.cases[i].revision);
            let current = bindings.get(&(&selected.case_id, &selected.variant_id));
            let before = run.results.len();
            let mut excluded = BTreeSet::new();
            for (target_index, target) in self.targets.iter().enumerate() {
                let candidates: Vec<_> = current
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|&i| {
                        profiles
                            .get(&self.bindings[i].profile_id)
                            .is_none_or(|&p| applies(&self.profiles[p], target))
                    })
                    .collect();
                if let Some(bound) = current
                    && candidates.is_empty()
                {
                    for &i in bound {
                        excluded.insert((&target.id, &self.bindings[i].profile_id));
                    }
                    continue;
                }
                let index = run.results.len();
                run.results.push(selected.row(revision, Some(target)));
                let row = &mut run.results[index];
                let Some(case_index) = case else {
                    row.reason = "Selected case no longer exists".into();
                    continue;
                };
                let family = &self.cases[case_index];
                if let Err(error) = family.resolve(&selected.variant_id) {
                    row.reason = error.to_string();
                    continue;
                }
                let binding_index = match candidates.as_slice() {
                    [] => {
                        row.outcome = Unverified;
                        row.reason = "No binding for this case revision and variant".into();
                        if family.checks().any(|check| !check.manual_by.is_empty()) {
                            row.record(family, None, None, &[])?;
                        }
                        continue;
                    }
                    [i] => *i,
                    _ => {
                        row.reason = "Ambiguous bindings for this variant and target".into();
                        continue;
                    }
                };
                let binding = &self.bindings[binding_index];
                row.native_id.clone_from(&binding.native_id);
                row.profile_id.clone_from(&binding.profile_id);
                let Some(&profile_index) = profiles.get(&binding.profile_id) else {
                    row.reason = "Missing run profile".into();
                    continue;
                };
                let profile = &self.profiles[profile_index];
                let validate = || -> Result<()> {
                    binding.validate()?;
                    ensure!(
                        family.implementation != "manual",
                        "A manual procedure cannot have a native runner"
                    );
                    authorize(profile, target)?;
                    profile.execution(std::slice::from_ref(&binding.native_id))?;
                    ensure!(
                        identities[&(&binding.profile_id, &binding.native_id)] == 1,
                        "Native ID maps to more than one variant"
                    );
                    for id in &binding.check_ids {
                        ensure!(
                            family.checks().any(|c| &c.id == id
                                && c.manual_by.is_empty()
                                && !airstrike_cases::MANUAL_COMPARISONS
                                    .contains(&c.comparison.as_str())),
                            "Unknown or manual check {id} in binding"
                        );
                    }
                    Ok(())
                };
                if let Err(error) = validate() {
                    row.reason = error.to_string();
                    continue;
                }
                row.outcome = Unverified;
                row.reason = "Awaiting collection".into();
                let batch = grouped
                    .entry((&target.id, &profile.id))
                    .or_insert_with(|| Batch::new(target_index, profile_index));
                let member = Member {
                    row: index,
                    case: case_index,
                    binding: binding_index,
                };
                batch.members.push(member);
                batch.remaining.push(member);
            }
            if run.results.len() == before {
                run.results.push(selected.row(revision, None));
            } else {
                // An unmatched selection already has a blocked row. Summarize
                // only omissions on other targets for applicable selections.
                for key in excluded {
                    *exclusions.entry(key).or_insert(0usize) += 1;
                }
            }
        }
        for ((target, profile), count) in exclusions {
            let noun = if count == 1 { "variant" } else { "variants" };
            run.issues.push(format!(
                "Profile {profile} excludes target {target} for {count} selected {noun}."
            ));
        }
        Ok((run, grouped.into_values().collect()))
    }
}

impl Selection {
    fn row(&self, revision: u32, target: Option<&Target>) -> VariantResult {
        VariantResult {
            case_id: self.case_id.clone(),
            revision,
            variant_id: self.variant_id.clone(),
            target: target.map(|t| t.id.clone()).unwrap_or_default(),
            build: target.map(|t| t.build.clone()).unwrap_or_default(),
            profile_id: String::new(),
            native_id: String::new(),
            outcome: Blocked,
            reason: "No authorized target matches this selection".into(),
            attempts: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::campaign;

    #[test]
    fn never_expand_the_selection_or_run_missing_revisions() {
        let mut c = campaign();
        let old = c.bindings[0].clone();
        c.bindings[0].revision -= 1;
        assert_eq!(c.prepare().unwrap().0.results[0].outcome, Unverified);
        c.bindings.push(old);
        let (_, batches) = c.prepare().unwrap();
        assert_eq!(batches[0].ids(&c), ["test_api.py::test_rename"]);
        c.selected[0].variant_id = "deleted".into();
        let (run, batches) = c.prepare().unwrap();
        assert!(batches.is_empty());
        assert_eq!(run.results[0].outcome, Blocked);
        c.selected.clear();
        let (run, batches) = c.prepare().unwrap();
        assert!(batches.is_empty() && run.results.is_empty());
        assert!(!run.issues.is_empty());
    }

    #[test]
    fn profiles_cannot_grant_access_or_override_manual_checks() {
        let mut c = campaign();
        c.profiles[0].targets.push("other".into());
        assert!(c.prepare().unwrap().0.results[0].target.is_empty());
        c.profiles[0].targets.clear();
        c.profiles[0].resources.push("db".into());
        assert!(c.prepare().unwrap().0.results[0].reason.contains("outside"));
        c.targets[0].resources.push("db".into());
        c.profiles[0].prerequisites.push("ready".into());
        assert!(
            c.prepare().unwrap().0.results[0]
                .reason
                .contains("Missing capability")
        );
        c.targets[0].capabilities.push("ready".into());
        c.cases[0].implementation = "manual".into();
        assert!(c.prepare().unwrap().1.is_empty());
        c.cases[0].implementation.clear();
        c.cases[0].steps[1].checks[0].comparison = "judgment".into();
        assert!(c.prepare().unwrap().1.is_empty());
        c.cases[0].steps[1].checks[0].manual_by = "operator".into();
        assert!(c.prepare().unwrap().0.results[0].reason.contains("manual"));
        c.bindings.clear();
        let (run, batches) = c.prepare().unwrap();
        assert!(batches.is_empty());
        assert_eq!(run.results[0].attempts[0].checks[0].manual_by, "operator");
    }

    #[test]
    fn shared_resources_wait_and_failed_dependencies_block() {
        let mut c = campaign();
        c.profiles[0].resources.push("files".into());
        c.targets[0].resources.push("files".into());
        let mut child = c.profiles[0].clone();
        child.id = "child".into();
        c.profiles.push(child);
        let (mut run, mut batches) = c.prepare().unwrap();
        let child = Batch::new(0, 1);
        batches[0].active = Some(1);
        assert!(!child.ready(&c, &batches, &run).unwrap());
        batches[0].finish(&mut run, Failed, "bad request");
        assert!(child.ready(&c, &batches, &run).unwrap());
        c.profiles[1].depends_on.push("api".into());
        assert!(child.ready(&c, &batches, &run).is_err());
        run.results[0].outcome = Passed;
        assert!(child.ready(&c, &batches, &run).unwrap());
        batches[0].held = true;
        assert!(child.ready(&c, &batches, &run).is_err());
        assert!(child.ready(&c, &[], &run).is_err());
    }

    #[test]
    fn ambiguous_bindings_are_never_assigned_by_position() {
        let mut c = campaign();
        c.bindings.push(c.bindings[0].clone());
        let (run, batches) = c.prepare().unwrap();
        assert!(batches.is_empty());
        assert!(run.results[0].reason.contains("Ambiguous"));
        c.bindings[1].variant_id = "other".into();
        let (run, batches) = c.prepare().unwrap();
        assert!(batches.is_empty());
        assert!(run.results[0].reason.contains("Native ID"));
    }
}
