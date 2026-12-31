//! Prior bindings are not proof that an executable still exists. Keep human
//! assets intact and reconstruct missing generated scripts under their exact
//! profile, rather than introducing a second binding for the same variant.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::Case;
use airstrike_discovery::redact;
use airstrike_harness::Stage;
use airstrike_runner::{Binding, RunProfile, Runner};
use anyhow::{Result, ensure};
use serde::Serialize;

use crate::Assignment;

type Identity = (String, u32, String);

fn identity(binding: &Binding) -> Identity {
    (
        binding.case_id.clone(),
        binding.revision,
        binding.variant_id.clone(),
    )
}

fn profile(ctx: &Stage, b: &Binding) -> Result<RunProfile> {
    let p: RunProfile = ctx.json(&format!("profiles/{}.json", b.profile_id))?;
    ensure!(p.id == b.profile_id, "Profile ID mismatch");
    p.execution(std::slice::from_ref(&b.native_id))?;
    Ok(p)
}

// The executor needs exactly one binding per variant and target. An
// unrestricted profile competes with every other profile for the variant.
fn ambiguous_profiles(ctx: &Stage, bindings: &[Binding]) -> BTreeSet<String> {
    // Leave unreadable profiles for inspection to report individually.
    let profiles: Vec<_> = bindings
        .iter()
        .filter_map(|b| profile(ctx, b).ok())
        .collect();
    if profiles.len() > 1 && profiles.iter().any(|p| p.targets.is_empty()) {
        return profiles.into_iter().map(|p| p.id).collect();
    }
    let mut owners = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for p in &profiles {
        for target in &p.targets {
            if let Some(other) = owners.insert(target, &p.id) {
                ambiguous.insert(other.clone());
                ambiguous.insert(p.id.clone());
            }
        }
    }
    ambiguous
}

#[derive(Debug, Serialize)]
pub struct Restore {
    pub(crate) profile_id: String,
    pub(crate) replace: bool,
    runner: Runner,
    targets: Vec<String>,
    prerequisites: Vec<String>,
    resources: Vec<String>,
    check_ids: Vec<String>,
}

impl Restore {
    fn same_limits(&self, other: &Self) -> bool {
        self.runner == other.runner
            && self.targets == other.targets
            && self.prerequisites == other.prerequisites
            && self.resources == other.resources
    }

    pub(crate) fn check_limits(
        &self,
        proposal: &crate::proposal::Proposal,
        targets: &[String],
    ) -> Result<()> {
        ensure!(
            Some(self.runner) == proposal.runner
                && self.targets == targets
                && self.prerequisites == proposal.prerequisites
                && self.resources == proposal.resources,
            "Preserve the runner, targets, prerequisites and resources of {}.",
            self.profile_id
        );
        Ok(())
    }
}

#[derive(Default)]
pub struct Prior {
    pub ready: Vec<Binding>,
    pub restored_helpers: BTreeMap<String, String>,
    held: BTreeSet<Identity>,
    missing: BTreeMap<Identity, Restore>,
    designs: Option<BTreeMap<String, String>>,
}

impl Prior {
    pub fn load(
        ctx: &Stage,
        paths: &BTreeSet<String>,
        selected: &[Case],
        gaps: &mut Vec<String>,
    ) -> Result<Self> {
        let mut prior = Self {
            designs: ctx
                .evidence
                .get("design_digests")
                .map(|value| serde_json::from_value(value.clone()))
                .transpose()?,
            ..Self::default()
        };
        let active: BTreeSet<_> = selected
            .iter()
            .map(|c| (c.id.as_str(), c.revision))
            .collect();
        // The server checks the original Git snapshot, including shared setup,
        // fixtures, rules and procedure sources. A revision number cannot
        // establish that an externally edited input is unchanged.
        let mut current = BTreeMap::<Identity, Vec<Binding>>::new();
        let verified = ctx.evidence.get("valid_bindings");
        if let Some(rows) = verified {
            for binding in serde_json::from_value::<Vec<Binding>>(rows.clone())? {
                current.entry(identity(&binding)).or_default().push(binding);
            }
        }
        for (key @ (case, revision, variant), valid) in &mut current {
            if valid.len() < 2 || !active.contains(&(case.as_str(), *revision)) {
                continue;
            }
            let ambiguous = ambiguous_profiles(ctx, valid);
            if !ambiguous.is_empty() {
                prior.held.insert(key.clone());
                // Keep the key so a stale binding cannot become a replacement.
                valid.retain(|b| !ambiguous.contains(&b.profile_id));
                gaps.push(redact(&format!(
                    "{case} / {variant} / Ambiguous bindings for overlapping targets. Review profiles {}.",
                    ambiguous.into_iter().collect::<Vec<_>>().join(", ")
                )));
            }
        }
        for path in paths
            .iter()
            .filter(|p| p.starts_with("bindings/") && p.ends_with(".json"))
        {
            let rows = match ctx.json::<Vec<Binding>>(path) {
                Ok(rows) if rows.iter().all(|b| b.validate().is_ok()) => rows,
                _ => {
                    let reason = if prior.hold_invalid(ctx, path, selected) {
                        "New bindings for matching variants are on hold."
                    } else {
                        "No selected variant could be identified."
                    };
                    gaps.push(redact(&format!(
                        "{path} / Invalid binding file. {reason} Review and repair the original file."
                    )));
                    continue;
                }
            };
            let mut issues = BTreeSet::new();
            for binding in rows {
                if !active.contains(&(binding.case_id.as_str(), binding.revision)) {
                    continue;
                }
                let key = identity(&binding);
                let replace = match current.get(&key) {
                    // A later binding for the same variant supersedes a stale one.
                    Some(valid) if !valid.contains(&binding) => continue,
                    Some(_) => false,
                    None if verified.is_some() && prior.designs.is_some() => true,
                    None => {
                        prior.held.insert(key);
                        let reason = if verified.is_some() {
                            "Design inputs changed. Reimplement the affected test."
                        } else {
                            "Cannot verify the original design. Refresh the binding inventory."
                        };
                        issues.insert(format!("{path} / {reason}"));
                        continue;
                    }
                };
                let available = prior.inspect(ctx, paths, path, &binding, replace);
                match available {
                    Ok(None) => prior.ready.push(binding),
                    Ok(Some(restore)) => {
                        if prior
                            .missing
                            .get(&key)
                            .is_some_and(|old| !old.same_limits(&restore))
                        {
                            prior.held.insert(key);
                            issues.insert(format!(
                                "{path} / Conflicting prior profile limits. Review the variant."
                            ));
                            continue;
                        }
                        prior.missing.insert(key, restore);
                    }
                    Err(error) => {
                        prior.held.insert(key);
                        issues.insert(redact(&format!(
                            "{path} / {error}. Review the original binding."
                        )));
                    }
                }
            }
            gaps.extend(issues);
        }
        Ok(prior)
    }

    // The server rejects the complete file if any row is invalid. Use
    // recoverable identities only to prevent a second binding. When a
    // generated file is unreadable, keep its family on hold for review.
    fn hold_invalid(&mut self, ctx: &Stage, path: &str, selected: &[Case]) -> bool {
        let raw = ctx.json::<serde_json::Value>(path).unwrap_or_default();
        let rows = raw
            .as_array()
            .map_or(std::slice::from_ref(&raw), Vec::as_slice);
        let mut matched = false;
        for case in selected {
            let generated =
                path.starts_with(&format!("bindings/{}", crate::render::profile_prefix(case)));
            for row in rows {
                let owner = row["case_id"]
                    .as_str()
                    .map_or(generated, |id| id == case.id);
                if !owner
                    || row["revision"]
                        .as_u64()
                        .is_some_and(|r| r != u64::from(case.revision))
                {
                    continue;
                }
                for variant in &case.variants {
                    if row["variant_id"].as_str().is_none_or(|id| id == variant.id) {
                        matched = true;
                        self.held
                            .insert((case.id.clone(), case.revision, variant.id.clone()));
                    }
                }
            }
        }
        matched
    }

    // Only a generated import with an exact content ID authorizes restoration.
    // Never point an old script at a newer helper or replace a local edit.
    fn helper(
        &mut self,
        ctx: &Stage,
        paths: &BTreeSet<String>,
        runner: Runner,
        script: &str,
    ) -> Result<()> {
        let (prefix, suffix, ext, bundled) = match runner {
            Runner::Pytest => (
                "from probe_",
                " import Probe as _Probe",
                "py",
                include_str!("../templates/probe.py"),
            ),
            Runner::Playwright => (
                "const { Probe: _Probe } = require('../support/probe_",
                ".js')",
                "js",
                include_str!("../templates/probe.js"),
            ),
            Runner::Cargo => (
                "#[path = \"../support/probe_",
                ".rs\"]",
                "rs",
                include_str!("../templates/probe.rs"),
            ),
        };
        for id in script
            .lines()
            .filter_map(|line| line.strip_prefix(prefix)?.strip_suffix(suffix))
        {
            ensure!(
                id.len() == 12 && id.bytes().all(|c| c.is_ascii_hexdigit()),
                "Unexpected helper import"
            );
            let path = format!("tests/support/probe_{id}.{ext}");
            if paths.contains(&path) {
                ensure!(
                    crate::render::digest(ctx.read(&path)?.as_bytes()) == id,
                    "Edited test helper {path}"
                );
            } else {
                ensure!(
                    crate::render::digest(bundled.as_bytes()) == id,
                    "Missing test helper {path}"
                );
                self.restored_helpers
                    .entry(path)
                    .or_insert_with(|| bundled.into());
            }
        }
        Ok(())
    }

    fn inspect(
        &mut self,
        ctx: &Stage,
        paths: &BTreeSet<String>,
        path: &str,
        b: &Binding,
        replace: bool,
    ) -> Result<Option<Restore>> {
        let id = &b.profile_id;
        let p = profile(ctx, b)?;
        let generated = path == format!("bindings/{id}.json") && id.starts_with("case_");
        let root = format!("tests/{id}");
        if replace {
            let original_args = match p.runner {
                Runner::Pytest => vec![root.clone()],
                Runner::Cargo => vec![
                    "--manifest-path".into(),
                    format!("{root}/Cargo.toml"),
                    "--lib".into(),
                ],
                Runner::Playwright => {
                    vec!["--config".into(), format!("{root}/playwright.config.js")]
                }
            };
            ensure!(
                generated
                    && p.args == original_args
                    && p.env.is_empty()
                    && p.depends_on.is_empty()
                    && p.retries == 0
                    && p.timeout_secs == 300,
                "Design changed. Review the custom profile before replacing its test"
            );
        }
        let script = match p.runner {
            Runner::Pytest => b.native_id.split_once("::").unwrap().0.to_owned(),
            Runner::Cargo if generated => format!("{root}/lib.rs"),
            Runner::Playwright if generated => format!("{root}/case.spec.js"),
            // No fixed source-file convention for custom Rust and Playwright suites.
            _ => return Ok(None),
        };
        if !replace && paths.contains(&script) {
            if generated {
                let required: &[&str] = match p.runner {
                    Runner::Pytest => &["rows.json"],
                    Runner::Playwright => &["rows.json", "playwright.config.js"],
                    Runner::Cargo => &["Cargo.toml"],
                };
                for name in required {
                    let file = format!("{root}/{name}");
                    ensure!(paths.contains(&file), "Missing test asset {file}");
                }
                self.helper(ctx, paths, p.runner, &ctx.read(&script)?)?;
            }
            return Ok(None);
        }
        ensure!(
            generated && script.starts_with(&format!("{root}/")),
            "Review the user-managed script"
        );
        // Do not expose other profile fields such as environment or command arguments.
        Ok(Some(Restore {
            profile_id: id.clone(),
            replace,
            runner: p.runner,
            targets: p.targets,
            prerequisites: p.prerequisites,
            resources: p.resources,
            check_ids: b.check_ids.clone(),
        }))
    }

    pub fn prepare(&self, ctx: &Stage, case: Case) -> Result<Assignment> {
        Assignment::prepare_with_repairs(
            case,
            &self.ready,
            |p| ctx.json(p),
            |case, variant| {
                self.missing
                    .contains_key(&(case.id.clone(), case.revision, variant.to_owned()))
            },
        )
    }

    pub fn restrict(&mut self, job: &mut Assignment) {
        if let Some(designs) = &self.designs {
            let Some(digest) = designs.get(&job.case.id).filter(|v| !v.is_empty()) else {
                job.gaps.push(format!("{} has no verified design. Review the primary suite, fixtures, rules and source pins.", job.case.id));
                job.automated.clear();
                job.preserved = 0;
                job.manual = 0;
                return;
            };
            job.design_digest = Some(digest.clone());
        }
        job.automated.retain(|variant, checks| {
            let key = (job.case.id.clone(), job.case.revision, variant.clone());
            if self.held.contains(&key) {
                return false;
            }
            if let Some(mut old) = self.missing.remove(&key) {
                if old.replace {
                    old.check_ids.clone_from(checks);
                }
                job.restore.insert(variant.clone(), old);
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assignment::tests::sample, proposal::tests::proposal, render::render};
    use airstrike_codex::Client;
    use airstrike_harness::Project;
    use serde_json::{Value, json};
    use std::fs;
    use tokio::sync::mpsc;

    fn load(ctx: &Stage, case: &Case, setup: &str) -> Result<Assignment> {
        let mut paths = BTreeSet::new();
        for dir in ["bindings", "tests", "profiles"] {
            paths.extend(ctx.list(dir)?);
        }
        let mut gaps = vec![];
        let mut prior = Prior::load(ctx, &paths, std::slice::from_ref(case), &mut gaps)?;
        assert!(gaps.is_empty(), "{gaps:?}");
        let mut job = prior.prepare(ctx, case.clone())?;
        job.include_suite(serde_json::from_value(json!({
            "schema_version":1,"id":"docs","revision":1,"title":"Documents",
            "purpose":"Persistence","boundary":"API","setup":setup,"case_ids":["save"]
        }))?)?;
        prior.restrict(&mut job);
        Ok(job)
    }

    fn stage(dir: &tempfile::TempDir) -> Stage {
        Stage::new(
            "implement",
            Project::default(),
            None,
            dir.path().into(),
            String::new(),
            Value::Null,
            Client::new(dir.path()),
            0,
            mpsc::unbounded_channel().0,
        )
    }

    #[test]
    fn only_retain_bindings_with_disjoint_targets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ctx = stage(&dir);
        fs::create_dir(dir.path().join("bindings"))?;
        fs::create_dir(dir.path().join("profiles"))?;
        let mut case = sample();
        case.steps[0].checks.truncate(1);
        let binding = |id: &str| {
            json!({
                "profile_id":id, "case_id":"save", "revision":3,
                "variant_id":"empty", "native_id":"test_save", "check_ids":["title"]
            })
        };
        let profile = |id: &str, targets: &[&str]| {
            fs::write(
                dir.path().join(format!("profiles/{id}.json")),
                json!({"schema_version":1, "id":id, "runner":"cargo", "targets":targets})
                    .to_string(),
            )
        };
        let rows = json!([binding("first"), binding("second"), binding("third")]);
        let file = "bindings/custom.json";
        fs::write(dir.path().join(file), rows.to_string())?;
        ctx.evidence = json!({"valid_bindings":rows});
        profile("first", &["linux", "macos"])?;
        profile("third", &["android"])?;
        for (targets, expected) in [
            (vec!["windows"], vec!["first", "second", "third"]),
            (vec!["windows", "macos"], vec!["third"]),
            (vec![], vec![]),
        ] {
            profile("second", &targets)?;
            let mut gaps = vec![];
            let mut prior = Prior::load(
                &ctx,
                &BTreeSet::from([file.into()]),
                std::slice::from_ref(&case),
                &mut gaps,
            )?;
            let ready: Vec<_> = prior.ready.iter().map(|b| b.profile_id.as_str()).collect();
            assert_eq!(ready, expected);
            if expected.len() == 3 {
                assert!(gaps.is_empty(), "{gaps:?}");
            } else {
                assert_eq!(gaps.len(), 1);
                assert!(gaps[0].contains("save / empty / Ambiguous bindings"));
                assert!(gaps[0].contains("first, second"));
            }
            let mut job = prior.prepare(&ctx, case.clone())?;
            prior.restrict(&mut job);
            assert_eq!(job.preserved, expected.len());
            assert!(!job.automated.contains_key("empty"));
            assert_eq!(job.automated["named"], ["title"]);
        }
        Ok(())
    }

    #[test]
    fn changed_inputs_produce_distinct_profiles_and_retain_only_current_bindings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ctx = stage(&dir);
        let mut case = sample();
        case.steps[0].checks.truncate(1);
        case.variants.truncate(1);
        case.fixtures.insert("record".into(), "v1".into());
        fs::create_dir(dir.path().join("fixtures"))?;
        let mut profiles = BTreeSet::new();
        for (fingerprint, setup, name) in [
            ("original", "New editor", "Draft"),
            ("new-setup", "Shared editor", "Draft"),
            ("new-fixture", "Shared editor", "Final"),
        ] {
            let record = json!({"id":"record","version":"v1","name":name});
            fs::write(dir.path().join("fixtures/record.json"), record.to_string())?;
            ctx.evidence = json!({"valid_bindings":[],"design_digests":{"save":fingerprint}});
            let assignment = load(&ctx, &case, setup)?;
            assert_eq!(assignment.preserved, 0);
            assert_eq!(assignment.automated["empty"], ["title"]);
            assert_eq!(assignment.references["fixtures/record.json"], record);
            if !profiles.is_empty() {
                assert!(assignment.restore["empty"].replace);
                let mut wider = proposal();
                wider["rows"][0]["targets"] = json!([]);
                assert!(render(&assignment, &serde_json::from_value(wider)?, &["local"]).is_err());
            }
            let output = render(
                &assignment,
                &serde_json::from_value(proposal())?,
                &["local"],
            )?;
            for (path, content) in &output.files {
                let file = dir.path().join(path);
                if path.starts_with("bindings/") {
                    let rows: Value = serde_json::from_str(content)?;
                    assert!(profiles.insert(rows[0]["profile_id"].as_str().unwrap().to_owned()));
                    ctx.evidence["valid_bindings"] = rows;
                }
                if file.exists() {
                    assert!(path.starts_with("tests/support/"));
                    assert_eq!(fs::read_to_string(file)?, *content);
                } else {
                    fs::create_dir_all(file.parent().unwrap())?;
                    fs::write(file, content)?;
                }
            }
            let repeated = load(&ctx, &case, setup)?;
            assert_eq!(repeated.preserved, 1);
            assert!(repeated.automated.is_empty());
            assert!(repeated.gaps.is_empty());
        }
        assert_eq!(profiles.len(), 3);
        ctx.evidence["design_digests"] = json!({});
        let invalid = load(&ctx, &case, "Shared editor")?;
        assert_eq!(invalid.preserved, 0);
        assert!(invalid.automated.is_empty());
        assert!(
            invalid
                .gaps
                .iter()
                .any(|g| g.contains("no verified design"))
        );
        Ok(())
    }
}
