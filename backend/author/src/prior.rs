//! Prior bindings are not proof that an executable still exists. Keep human
//! assets intact and reconstruct missing generated scripts under their exact
//! profile, rather than introducing a second binding for the same variant.
use std::collections::{BTreeMap, BTreeSet};

use airstrike_cases::Case;
use airstrike_discovery::redact;
use airstrike_harness::{Output, Stage};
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

#[derive(Debug, Serialize)]
pub struct Restore {
    pub(crate) profile_id: String,
    runner: Runner,
    targets: Vec<String>,
    prerequisites: Vec<String>,
    resources: Vec<String>,
    check_ids: Vec<String>,
}

#[derive(Default)]
pub struct Prior {
    pub ready: Vec<Binding>,
    held: BTreeSet<Identity>,
    missing: BTreeMap<Identity, Restore>,
}

impl Prior {
    pub fn load(
        ctx: &Stage,
        paths: &BTreeSet<String>,
        selected: &[Case],
        gaps: &mut Vec<String>,
    ) -> Result<Self> {
        let mut prior = Self::default();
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
        for path in paths
            .iter()
            .filter(|p| p.starts_with("bindings/") && p.ends_with(".json"))
        {
            let mut issues = BTreeSet::new();
            for binding in ctx.json::<Vec<Binding>>(path)? {
                if !active.contains(&(binding.case_id.as_str(), binding.revision)) {
                    continue;
                }
                let key = identity(&binding);
                match current.get(&key) {
                    // A later binding for the same variant supersedes a stale one.
                    Some(valid) if !valid.contains(&binding) => continue,
                    Some(_) => {}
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
                }
                let available = prior.inspect(ctx, paths, path, &binding);
                match available {
                    Ok(None) => prior.ready.push(binding),
                    Ok(Some(restore)) => {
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

    fn inspect(
        &self,
        ctx: &Stage,
        paths: &BTreeSet<String>,
        path: &str,
        b: &Binding,
    ) -> Result<Option<Restore>> {
        b.validate()?;
        let id = &b.profile_id;
        let p: RunProfile = ctx.json(&format!("profiles/{id}.json"))?;
        ensure!(p.id == *id, "Profile ID mismatch");
        p.execution(std::slice::from_ref(&b.native_id))?;
        let generated = path == format!("bindings/{id}.json") && id.starts_with("case_");
        let root = format!("tests/{id}");
        let script = match p.runner {
            Runner::Pytest => b.native_id.split_once("::").unwrap().0.to_owned(),
            Runner::Cargo if generated => format!("{root}/lib.rs"),
            Runner::Playwright if generated => format!("{root}/case.spec.js"),
            // No fixed source-file convention for custom Rust and Playwright suites.
            _ => return Ok(None),
        };
        if paths.contains(&script) {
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
            }
            return Ok(None);
        }
        ensure!(
            generated && script.starts_with(&format!("{root}/")),
            "User-managed script is missing"
        );
        // Do not expose other profile fields such as environment or command arguments.
        Ok(Some(Restore {
            profile_id: id.clone(),
            runner: p.runner,
            targets: p.targets,
            prerequisites: p.prerequisites,
            resources: p.resources,
            check_ids: b.check_ids.clone(),
        }))
    }

    pub fn restrict(&mut self, job: &mut Assignment) {
        job.automated.retain(|variant, _| {
            let key = (job.case.id.clone(), job.case.revision, variant.clone());
            if self.held.contains(&key) {
                return false;
            }
            if let Some(old) = self.missing.remove(&key) {
                job.restore.insert(variant.clone(), old);
            }
            true
        });
    }
}

/// The normal delivery check then compares the entire binding and profile
/// with their original bytes. A proposal cannot widen access during a repair.
pub fn check_repairs(job: &Assignment, output: &Output) -> Result<()> {
    for pin in job.restore.values() {
        ensure!(
            output
                .files
                .contains_key(&format!("bindings/{}.json", pin.profile_id)),
            "Restore all variants under the original profile {}",
            pin.profile_id
        );
    }
    Ok(())
}
