use std::collections::BTreeSet;

use anyhow::{Result, bail, ensure};

use crate::{Binding, Invocation, RunProfile, Runner};

pub(crate) fn identifier(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn identifiers(ids: &[String]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        ensure!(
            identifier(id) && seen.insert(id),
            "invalid or duplicate identifier"
        );
    }
    Ok(())
}

fn relative(path: &str) -> bool {
    !path.starts_with(['-', '@'])
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn native_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with(['-', '@'])
        && id.trim() == id
        && !id.chars().any(char::is_control)
}

impl Binding {
    /// Check local identity. The campaign validates cross-record references.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            [&self.profile_id, &self.case_id, &self.variant_id]
                .iter()
                .all(|id| identifier(id)),
            "invalid binding identity"
        );
        ensure!(self.revision > 0, "missing case revision");
        ensure!(native_id(&self.native_id), "invalid native id");
        ensure!(
            !self.check_ids.is_empty(),
            "binding needs at least one check"
        );
        identifiers(&self.check_ids)
    }
}

impl RunProfile {
    /// Reject unknown versions, command overrides and invalid resource references.
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "unsupported run profile version");
        ensure!(identifier(&self.id), "invalid profile id");
        ensure!(self.timeout_secs > 0, "missing timeout");
        ensure!(
            self.retries == 0 || self.runner == Runner::Playwright,
            "only Playwright supports native retries"
        );
        for ids in [
            &self.targets,
            &self.resources,
            &self.prerequisites,
            &self.depends_on,
        ] {
            identifiers(ids)?;
        }
        ensure!(
            !self.depends_on.contains(&self.id),
            "profile depends on itself"
        );
        for (key, value) in &self.env {
            ensure!(
                airstrike_sandbox::valid_test_env(key, value),
                "invalid TEST_ environment entry"
            );
        }
        if self.runner == Runner::Pytest {
            ensure!(
                self.args.iter().all(|path| relative(path)),
                "pytest accepts only relative collection paths"
            );
            return Ok(());
        }
        let mut args = self.args.iter();
        let mut seen = BTreeSet::new();
        while let Some(arg) = args.next() {
            let kind = match (self.runner, arg.as_str()) {
                (Runner::Cargo, "--lib") => "target",
                (Runner::Cargo, "--test" | "--bin" | "-p" | "--package") => {
                    ensure!(
                        args.next().is_some_and(|v| identifier(v)),
                        "invalid Cargo package or target name"
                    );
                    if matches!(arg.as_str(), "-p" | "--package") {
                        "package"
                    } else {
                        "target"
                    }
                }
                (Runner::Cargo, "--manifest-path") | (Runner::Playwright, "--config") => {
                    ensure!(
                        args.next().is_some_and(|v| relative(v)),
                        "missing or invalid relative path"
                    );
                    "config"
                }
                (Runner::Playwright, "--project") => {
                    ensure!(
                        args.next()
                            .is_some_and(|v| native_id(v) && !v.contains(['*', '›'])),
                        "invalid Playwright project"
                    );
                    "project"
                }
                _ => bail!("unsupported profile argument"),
            };
            ensure!(seen.insert(kind), "duplicate {kind} argument");
        }
        Ok(())
    }

    pub(crate) fn validate_native(&self, id: &str) -> Result<()> {
        ensure!(native_id(id), "invalid native id");
        match self.runner {
            Runner::Pytest => {
                let Some((path, name)) = id.split_once("::") else {
                    bail!("missing pytest node")
                };
                ensure!(
                    relative(path) && path.ends_with(".py") && !name.is_empty(),
                    "invalid pytest node"
                );
                ensure!(
                    self.args.is_empty()
                        || self.args.iter().any(|p| p == path
                            || path.strip_prefix(p).is_some_and(|s| s.starts_with('/'))),
                    "pytest node outside collection paths"
                );
            }
            Runner::Cargo => ensure!(!id.contains(char::is_whitespace), "invalid Rust test name"),
            Runner::Playwright => {
                let path = if id.starts_with('[') {
                    id.split_once("] › ")
                        .filter(|(project, _)| !project.contains('›'))
                        .ok_or_else(|| anyhow::anyhow!("invalid Playwright project"))?
                        .1
                } else {
                    id
                };
                let Some((file, title)) = path.split_once(" › ") else {
                    bail!("missing Playwright title")
                };
                ensure!(
                    relative(file)
                        && !file.contains('›')
                        && title.split(" › ").all(|part| !part.is_empty()
                            && part.trim() == part
                            && !part.contains('›')),
                    "invalid Playwright selector"
                );
            }
        }
        Ok(())
    }

    /// List available tests using the same adapter, settings and sandbox as execution.
    pub fn collection(&self) -> Result<Invocation> {
        self.plan(None)
    }

    /// Run only the explicit, nonempty set of collected IDs authorized by the worker.
    pub fn execution(&self, selected: &[String]) -> Result<Invocation> {
        ensure!(!selected.is_empty(), "refusing to run an empty selection");
        let mut unique = BTreeSet::new();
        for id in selected {
            self.validate_native(id)?;
            ensure!(unique.insert(id), "duplicate native id");
        }
        self.plan(Some(selected))
    }

    /// Approved output names for an opted-in Playwright execution. Row
    /// numbers follow the read-only test list. Only failed attempts retain
    /// an image. The reporter cannot choose the path.
    pub fn screenshots(&self, selected: &[String]) -> Vec<String> {
        if self.runner != Runner::Playwright
            || self.env.get("TEST_CAPTURE_SCREENSHOTS").map(String::as_str) != Some("1")
        {
            return vec![];
        }
        (1..=selected.len())
            .flat_map(|row| {
                (1..=u64::from(self.retries) + 1)
                    .map(move |attempt| format!("screenshot-{row}-{attempt}.png"))
            })
            .take(6)
            .collect()
    }

    fn plan(&self, selection: Option<&[String]>) -> Result<Invocation> {
        self.validate()?;
        let mut call = Invocation {
            program: match self.runner {
                Runner::Pytest => "pytest",
                Runner::Cargo => "cargo",
                Runner::Playwright => "playwright",
            }
            .into(),
            args: vec![],
            env: self.env.clone(),
            files: Default::default(),
            report: None,
            events: None,
        };
        if selection.is_some() {
            call.events = Some("events.jsonl".into());
            call.env
                .insert("AIRSTRIKE_EVENTS".into(), "/output/events.jsonl".into());
        }
        let args = &mut call.args;
        match self.runner {
            Runner::Pytest => {
                call.env
                    .insert("PYTEST_DISABLE_PLUGIN_AUTOLOAD".into(), "1".into());
                call.env
                    .insert("PYTHONDONTWRITEBYTECODE".into(), "1".into());
                args.extend(["--rootdir=.", "--color=no", "-o", "addopts="].map(String::from));
                if let Some(ids) = selection {
                    call.report = Some("junit.xml".into());
                    args.extend(
                        [
                            "-v",
                            "-o",
                            "junit_family=xunit1",
                            "--junitxml=/output/junit.xml",
                        ]
                        .map(String::from),
                    );
                    args.extend_from_slice(ids);
                } else {
                    args.extend(["--collect-only".into(), "-q".into()]);
                    args.extend_from_slice(&self.args);
                }
            }
            Runner::Cargo => {
                call.env.insert("CARGO_NET_OFFLINE".into(), "true".into());
                // Several profiles can compile at once. Bound the compiler
                // pool during collection as well as during execution.
                args.extend(["test".into(), "--jobs=3".into()]);
                args.extend_from_slice(&self.args);
                if !self
                    .args
                    .iter()
                    .any(|v| matches!(v.as_str(), "--bin" | "--lib" | "--test"))
                {
                    args.push("--lib".into());
                }
                args.push("--".into());
                if let Some(ids) = selection {
                    args.extend(["--test-threads=1".into(), "--exact".into()]);
                    args.extend_from_slice(ids);
                } else {
                    args.push("--list".into());
                }
            }
            Runner::Playwright => {
                args.extend(
                    [
                        "test",
                        "--workers=1",
                        "--reporter=json",
                        "--no-deps",
                        "--update-snapshots=none",
                    ]
                    .map(String::from),
                );
                args.push(format!("--retries={}", self.retries));
                args.extend_from_slice(&self.args);
                if let Some(ids) = selection {
                    let lines = ids
                        .iter()
                        .map(|id| {
                            if id.starts_with('[') {
                                id.clone()
                            } else {
                                format!("[] › {id}")
                            }
                        })
                        .collect::<Vec<_>>();
                    call.files
                        .insert("airstrike-list.txt".into(), lines.join("\n"));
                    args.extend(["--test-list".into(), "airstrike-list.txt".into()]);
                } else {
                    args.push("--list".into());
                }
            }
        }
        Ok(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile;

    #[test]
    fn pytest_selects_exact_nodes_without_collection_paths() {
        let mut p = profile(Runner::Pytest);
        p.args.push("tests/api".into());
        let id = "tests/api/test_name.py::test_rename[a::b c]".to_owned();
        assert!(p.collection().unwrap().args.contains(&p.args[0]));
        let call = p.execution(std::slice::from_ref(&id)).unwrap();
        assert_eq!(call.program, "pytest");
        assert_eq!(call.args.last(), Some(&id));
        assert!(!call.args.contains(&p.args[0]));
        assert_eq!(call.report.as_deref(), Some("junit.xml"));
        assert!(
            p.execution(&["tests/api2/test_name.py::test_rename".into()])
                .is_err()
        );
        assert!(p.execution(&[id.clone(), id]).is_err());
        assert!(p.execution(&[]).is_err());
    }

    #[test]
    fn no_switches_paths_or_env_outside_the_profile_contract() {
        for (runner, args) in [
            (Runner::Pytest, vec!["--junitxml=elsewhere"]),
            (Runner::Pytest, vec!["@response"]),
            (Runner::Pytest, vec!["../tests"]),
            (Runner::Cargo, vec!["--lib", "--bin", "bin"]),
            (Runner::Cargo, vec!["--jobs=8"]),
            (Runner::Cargo, vec!["--config", "other"]),
            (Runner::Playwright, vec!["--config", "/outside"]),
            (Runner::Playwright, vec!["--project", "*"]),
        ] {
            let mut p = profile(runner);
            p.args = args.into_iter().map(String::from).collect();
            assert!(p.collection().is_err());
        }
        let mut p = profile(Runner::Cargo);
        p.env.insert("PATH".into(), "unsafe".into());
        assert!(p.collection().is_err());
        assert!(
            serde_json::from_str::<RunProfile>(
                r#"{"schema_version":1,"id":"a","runner":"pytest","command":"foo"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn reject_credential_keys_before_the_profile_reaches_a_worker() {
        let mut p = profile(Runner::Pytest);
        p.env.insert("TEST_PORT".into(), "8080".into());
        assert_eq!(p.collection().unwrap().env["TEST_PORT"], "8080");
        p.env.insert("TEST_TOKEN".into(), "sensitive-value".into());
        let error = p.validate().unwrap_err().to_string();
        assert!(!error.contains("sensitive-value"));
        assert!(p.collection().is_err());
        assert!(
            p.execution(&["tests/test_app.py::test_open".into()])
                .is_err()
        );
    }

    #[test]
    fn cargo_uses_one_test_binary_and_exact_names() {
        let mut p = profile(Runner::Cargo);
        assert_eq!(
            p.collection().unwrap().args,
            ["test", "--jobs=3", "--lib", "--", "--list"]
        );
        p.args = [
            "--manifest-path",
            "tests/demo/Cargo.toml",
            "--test",
            "contract",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            p.execution(&["write::read".into()]).unwrap().args,
            [
                "test",
                "--jobs=3",
                "--manifest-path",
                "tests/demo/Cargo.toml",
                "--test",
                "contract",
                "--",
                "--test-threads=1",
                "--exact",
                "write::read"
            ]
        );
    }

    #[test]
    fn screenshots_require_opt_in_and_use_bounded_selected_row_and_attempt_numbers() {
        let mut p = profile(Runner::Playwright);
        let selected = ["a.js › z", "a.js › b", "a.js › c", "a.js › d"].map(String::from);
        assert!(p.screenshots(&selected).is_empty());
        p.env.insert("TEST_CAPTURE_SCREENSHOTS".into(), "1".into());
        p.retries = 1;
        assert_eq!(
            p.screenshots(&selected),
            [
                "screenshot-1-1.png",
                "screenshot-1-2.png",
                "screenshot-2-1.png",
                "screenshot-2-2.png",
                "screenshot-3-1.png",
                "screenshot-3-2.png",
            ]
        );
        assert!(p.screenshots(&[]).is_empty());
        p.retries = u32::MAX;
        assert_eq!(p.screenshots(&selected).len(), 6);
        p.runner = Runner::Pytest;
        p.retries = 0;
        assert!(p.screenshots(&selected).is_empty());
    }

    #[test]
    fn playwright_list_never_injects_extra_tests() {
        let p = profile(Runner::Playwright);
        let plans = p
            .execution(&["[one] › a.js › test".into(), "b.js › test".into()])
            .unwrap();
        assert_eq!(
            plans.files["airstrike-list.txt"],
            "[one] › a.js › test\n[] › b.js › test"
        );
        assert!(p.execution(&["a.js › x\nb.js › y".into()]).is_err());
    }
}
