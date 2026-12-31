use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{RunProfile, Runner};

impl RunProfile {
    /// Decode native collection output. The worker must also check process
    /// status and compare the returned IDs with the exact frozen bindings.
    pub fn discover(&self, stdout: &str) -> Result<Vec<String>> {
        self.validate()?;
        let mut ids = Vec::new();
        match self.runner {
            Runner::Pytest => {
                ids.extend(
                    stdout
                        .lines()
                        .take_while(|line| !line.is_empty())
                        .filter(|line| line.contains(".py::"))
                        .map(String::from),
                );
                let count = stdout.lines().rev().find_map(|line| {
                    let mut tokens = line.split_whitespace();
                    let n = tokens.next()?;
                    if !matches!(tokens.next()?, "tests" | "test") || tokens.next()? != "collected"
                    {
                        return None;
                    }
                    if n == "no" {
                        Some(0)
                    } else {
                        n.parse::<usize>().ok()
                    }
                });
                ensure!(
                    count == Some(ids.len()),
                    "missing or inconsistent pytest collection count"
                );
            }
            Runner::Cargo => {
                // Each libtest binary prints a separate summary. Mixing binaries
                // makes a bare Rust test name ambiguous.
                let mut count = None;
                for line in stdout.lines() {
                    if let Some(test) = line.strip_suffix(": test") {
                        ids.push(test.into());
                    } else if let Some((n, rest)) = line.split_once(' ')
                        && (rest.starts_with("tests, ") || rest.starts_with("test, "))
                    {
                        ensure!(count.is_none(), "select one Cargo package and test binary");
                        count = Some(n.parse::<usize>()?);
                    }
                }
                ensure!(
                    count == Some(ids.len()),
                    "missing or inconsistent cargo test collection count"
                );
            }
            Runner::Playwright => playwright_tests(stdout, |id, _| {
                ids.push(id);
                Ok(())
            })?,
        }
        let mut seen = BTreeSet::new();
        for id in &ids {
            self.validate_native(id)?;
            ensure!(seen.insert(id.as_str()), "duplicate native id {id}");
        }
        if self.runner == Runner::Playwright {
            // Playwright's test-list also selects descendants of a suite.
            for id in &ids {
                for (end, _) in id.match_indices(" › ") {
                    ensure!(
                        !seen.contains(&id[..end]),
                        "Playwright test title also selects a suite"
                    );
                }
            }
        }
        Ok(ids)
    }
}

/// Both --list and the JSON reporter nest tests under file, suite and spec.
pub(crate) fn playwright_tests(
    stdout: &str,
    mut visit: impl FnMut(String, &Value) -> Result<()>,
) -> Result<()> {
    fn walk(
        node: &Value,
        path: &mut Vec<String>,
        visit: &mut impl FnMut(String, &Value) -> Result<()>,
    ) -> Result<()> {
        let Some(suites) = node.get("suites") else {
            return Ok(());
        };
        for suite in suites.as_array().context("invalid Playwright suites")? {
            let title = suite["title"]
                .as_str()
                .context("missing Playwright suite title")?;
            // The outermost suite is the file. Use the exact spec file below.
            let nested = !path.is_empty() && !title.is_empty();
            if nested {
                ensure!(
                    !title.contains('›') && title.trim() == title,
                    "ambiguous Playwright suite title"
                );
            }
            let pushed = nested || path.is_empty();
            if pushed {
                path.push(title.into());
            }
            for spec in suite["specs"]
                .as_array()
                .context("invalid Playwright specs")?
            {
                let file = spec["file"].as_str().context("missing Playwright file")?;
                let title = spec["title"].as_str().context("missing Playwright title")?;
                ensure!(
                    !file.contains('›')
                        && file.trim() == file
                        && !title.contains('›')
                        && !file.starts_with('['),
                    "ambiguous Playwright title"
                );
                let id = std::iter::once(file)
                    .chain(path[1..].iter().map(String::as_str))
                    .chain([title])
                    .collect::<Vec<_>>()
                    .join(" › ");
                for test in spec["tests"]
                    .as_array()
                    .context("missing Playwright tests")?
                {
                    let project = test["projectName"]
                        .as_str()
                        .context("missing Playwright project name")?;
                    ensure!(!project.contains('›'), "ambiguous Playwright project name");
                    visit(
                        if project.is_empty() {
                            id.clone()
                        } else {
                            format!("[{project}] › {id}")
                        },
                        test,
                    )?;
                }
            }
            walk(suite, path, visit)?;
            if pushed {
                path.pop();
            }
        }
        Ok(())
    }
    let root: Value = serde_json::from_str(stdout).context("invalid Playwright JSON")?;
    ensure!(root["suites"].is_array(), "missing Playwright suites");
    walk(&root, &mut Vec::new(), &mut visit)?;
    ensure!(
        root.get("errors")
            .is_none_or(|e| e.as_array().is_some_and(Vec::is_empty)),
        "Playwright reported a runner error"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile;

    #[test]
    fn pytest_includes_parameters_and_checks_the_count() {
        let p = profile(Runner::Pytest);
        let id = "tests/test_native.py::TestExample::test_name[a::b c]";
        assert_eq!(
            p.discover(&format!("{id}\n\n1 test collected in 0.00s\n"))
                .unwrap(),
            [id]
        );
        assert!(
            p.discover("no tests collected in 0.00s")
                .unwrap()
                .is_empty()
        );
        assert!(p.discover(&format!("{id}\n")).is_err());
        assert!(
            p.discover(&format!("{id}\n{id}\n\n2 tests collected in 0.01s"))
                .is_err()
        );
    }

    #[test]
    fn rust_disallows_multiple_binary_summaries_and_build_diagnostics() {
        let p = profile(Runner::Cargo);
        let sample = "api::request: test\n\n1 test, 0 benchmarks\n";
        assert_eq!(p.discover(sample).unwrap(), ["api::request"]);
        assert!(p.discover(&sample.repeat(2)).is_err());
        assert!(p.discover("Finished 'test' profile").is_err());
    }

    #[test]
    fn playwright_keeps_nested_suites_and_project_names() {
        let sample = r#"{"suites":[{"title":"sample.spec.js","specs":[],"suites":[
          {"title":"docs","specs":[{"file":"sample.spec.js","title":"rename","tests":[
            {"projectName":"one"},{"projectName":"two"}]}]}]},
          {"title":"other.spec.js","specs":[{"file":"other.spec.js","title":"read","tests":[{"projectName":""}]}]}]}"#;
        let p = profile(Runner::Playwright);
        assert_eq!(
            p.discover(sample).unwrap(),
            [
                "[one] › sample.spec.js › docs › rename",
                "[two] › sample.spec.js › docs › rename",
                "other.spec.js › read"
            ]
        );
        assert!(p.discover(&sample.replace("two", "one")).is_err());
        assert!(p.discover(r#"{"suites":[{"title":"a.js","specs":[{"file":"a.js","title":"group","tests":[{"projectName":"p"}]}],"suites":[{"title":"group","specs":[{"file":"a.js","title":"t","tests":[{"projectName":"p"}]}]}]}]}"#).is_err());
    }
}
