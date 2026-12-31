//! Read the supported native result formats. Do not infer any check from an exit code.

use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};

use crate::{Attempt, Outcome, Parsed, discovery::playwright_tests};

impl Attempt {
    pub(crate) fn new(id: &str, outcome: Outcome, reason: &str) -> Self {
        Self {
            native_id: id.into(),
            attempt: 1,
            outcome,
            reason: reason.chars().take(1024).collect(),
            observations: vec![],
            captures: BTreeMap::new(),
            capture_offsets: BTreeMap::new(),
            attachments: vec![],
            duration_ms: None,
            cleanup: None,
            started: !matches!(outcome, Outcome::Blocked | Outcome::Skipped),
            trials: 0,
        }
    }
}

pub(crate) fn cargo(stdout: &str, result: &mut Parsed) -> Result<()> {
    // Read only the libtest result block. A panic can quote any text, even
    // something that looks exactly like another test's verdict.
    let mut lines = stdout.lines().skip_while(|s| s.trim().is_empty());
    let header = lines
        .next()
        .and_then(|s| s.strip_prefix("running "))
        .context("missing Rust test result block")?;
    let (count, unit) = header.split_once(' ').context("invalid Rust test count")?;
    ensure!(matches!(unit, "test" | "tests"), "invalid Rust test header");
    let expected = count.parse::<usize>()?;
    for line in lines {
        let Some(test) = line.strip_prefix("test ") else {
            break;
        };
        let Some((name, status)) = test.split_once(" ...") else {
            break;
        };
        let id = name.strip_suffix(" - should panic").unwrap_or(name);
        let (outcome, reason) = match status.trim() {
            "ok" => (Outcome::Passed, ""),
            "FAILED" => (Outcome::Failed, "Rust test failed"),
            "ignored" => (Outcome::Skipped, "ignored"),
            x if x.starts_with("ignored, ") => (Outcome::Skipped, &x["ignored, ".len()..]),
            "" => (Outcome::Incomplete, "test started without a verdict"),
            _ => (Outcome::Unverified, "unsupported Rust test verdict"),
        };
        result.attempts.push(Attempt::new(id, outcome, reason));
    }
    ensure!(
        result.attempts.len() == expected,
        "incomplete Rust test result block"
    );
    Ok(())
}

pub(crate) fn playwright(stdout: &str, result: &mut Parsed) -> Result<()> {
    playwright_tests(stdout, |id, test| {
        for native in test["results"]
            .as_array()
            .context("missing Playwright results")?
        {
            let retry = native["retry"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .and_then(|n| n.checked_add(1))
                .context("missing or invalid Playwright retry")?;
            let expected = test["expectedStatus"].as_str();
            let (outcome, fallback) = match native["status"].as_str() {
                Some("passed") if expected == Some("failed") => {
                    (Outcome::Failed, "expected failure unexpectedly passed")
                }
                Some("passed") => (Outcome::Passed, ""),
                Some("failed") if expected == Some("failed") => {
                    (Outcome::Skipped, "known expected failure")
                }
                Some("failed") => (Outcome::Failed, "Playwright test failed"),
                Some("skipped") => (Outcome::Skipped, "Playwright skipped this test"),
                Some("interrupted") => (Outcome::Incomplete, "Playwright interrupted this test"),
                Some("timedOut") => (Outcome::Incomplete, "Playwright timed out"),
                _ => (Outcome::Unverified, "unsupported Playwright status"),
            };
            let reason = native["error"]["message"]
                .as_str()
                .or_else(|| native["annotations"][0]["description"].as_str())
                .unwrap_or(fallback);
            let mut attempt = Attempt::new(&id, outcome, reason);
            attempt.attempt = retry;
            attempt.duration_ms = native["duration"].as_u64();
            if let Some(files) = native["attachments"].as_array() {
                // Keep a label even if no name is present. Neither the path
                // nor the body is an approved, individually retrievable file.
                for file in files {
                    let label = file["name"]
                        .as_str()
                        .map(str::trim)
                        .filter(|name| {
                            !name.is_empty()
                                && !name.contains(['/', '\\'])
                                && !name.chars().any(char::is_control)
                        })
                        .unwrap_or("unnamed attachment");
                    attempt.attachments.push(label.chars().take(128).collect());
                }
            }
            result.attempts.push(attempt);
        }
        Ok(())
    })
}

// Match pytest's JUnit classname construction. A parameter can contain "::".
fn junit_key(id: &str) -> Option<(String, String)> {
    let (file, node) = id.split_once("::")?;
    let (base, params) = node.split_at(node.find('[').unwrap_or(node.len()));
    let mut class = file.strip_suffix(".py")?.replace('/', ".");
    let name = match base.rsplit_once("::") {
        Some((parent, method)) => {
            class.push('.');
            class.push_str(&parent.replace("::", "."));
            method
        }
        None => base,
    };
    Some((class, format!("{name}{params}")))
}

pub(crate) fn pytest(selected: &[String], report: Option<&str>, result: &mut Parsed) -> Result<()> {
    let xml = roxmltree::Document::parse(report.context("missing pytest JUnit XML")?)
        .context("invalid pytest JUnit XML")?;
    ensure!(
        matches!(
            xml.root_element().tag_name().name(),
            "testsuites" | "testsuite"
        ),
        "unsupported JUnit root"
    );
    let mut names = BTreeMap::<_, Vec<&str>>::new();
    for id in selected {
        if let Some(key) = junit_key(id) {
            names.entry(key).or_default().push(id);
        }
    }
    let mut rows = BTreeMap::<&str, usize>::new();
    for row in xml.descendants().filter(|n| n.has_tag_name("testcase")) {
        let (Some(class), Some(name)) = (row.attribute("classname"), row.attribute("name")) else {
            result
                .issues
                .push("missing pytest testcase identity".into());
            continue;
        };
        let file = row.attribute("file");
        let mut matches = names
            .get(&(class.to_string(), name.to_string()))
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| {
                file.is_none_or(|file| id.split_once("::").is_some_and(|(path, _)| path == file))
            });
        let Some(id) = matches.next() else {
            result.unknown.push(format!("{class}::{name}"));
            continue;
        };
        if matches.next().is_some() {
            result
                .issues
                .push(format!("ambiguous pytest identity {class}::{name}"));
            continue;
        }
        let mut attempt = Attempt::new(id, Outcome::Passed, "");
        attempt.duration_ms = row
            .attribute("time")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| (n * 1000.0).round() as u64);
        for entry in row.children().filter(|n| n.is_element()) {
            let message = entry.attribute("message").or(entry.text()).unwrap_or("");
            match entry.tag_name().name() {
                "failure" => attempt.outcome = Outcome::Failed,
                "error" if message.starts_with("failed on teardown") => {
                    attempt.cleanup = Some(Outcome::Failed);
                    if attempt.outcome != Outcome::Failed {
                        attempt.outcome = Outcome::Incomplete;
                    }
                }
                "error" if message.starts_with("failed on setup") => {
                    attempt.outcome = Outcome::Blocked;
                    attempt.started = false;
                }
                "skipped" => {
                    attempt.outcome = Outcome::Skipped;
                    attempt.started = false;
                }
                "properties" | "system-err" | "system-out" => continue,
                _ => attempt.outcome = Outcome::Unverified,
            }
            attempt.reason = message.chars().take(1024).collect();
        }
        // A failed call and a failed teardown appear as separate testcase
        // nodes with the same name. They belong to one attempt.
        if attempt.cleanup.is_some()
            && let Some(index) = rows.get(id)
            && let Some(first) = result.attempts.get_mut(*index)
            && first.outcome == Outcome::Failed
            && first.cleanup.is_none()
        {
            first.cleanup = attempt.cleanup;
            first.reason.push_str(" | ");
            first.reason.push_str(&attempt.reason);
            continue;
        }
        rows.insert(id, result.attempts.len());
        result.attempts.push(attempt);
    }
    Ok(())
}

/// Pytest emits verbose start and verdict lines before flushing JUnit.
pub(crate) fn pytest_interrupted(selected: &[String], stdout: &str, result: &mut Parsed) {
    let mut in_tests = false;
    let mut pending_cleanup = None;
    for line in stdout.lines() {
        if line.contains("collected ") && line.contains(" item") {
            in_tests = true;
            continue;
        }
        if in_tests && line.starts_with("====") {
            break;
        }
        if !in_tests || !line.contains(".py::") {
            continue;
        }
        let Some(id) = selected.iter().find(|id| {
            line.strip_prefix(id.as_str())
                .is_some_and(|s| s.starts_with(' ') || s.is_empty())
        }) else {
            continue;
        };
        let status = line[id.len()..].split_whitespace().next();
        if let Some(previous) = result.attempts.last_mut()
            && &previous.native_id == id
        {
            if status == Some("ERROR") && pending_cleanup.is_some() {
                previous.cleanup = Some(Outcome::Failed);
                pending_cleanup = None;
            }
            continue;
        }
        let (outcome, reason) = match status {
            Some("FAILED") => (
                Outcome::Failed,
                "pytest reported failure before JUnit was saved",
            ),
            Some("SKIPPED" | "XFAIL") => (Outcome::Skipped, "pytest skipped the test"),
            _ => (
                Outcome::Incomplete,
                "pytest started the test without a complete report",
            ),
        };
        // Pytest reports the call before starting fixture teardown. Only
        // the final call may still be waiting for teardown when output ends.
        pending_cleanup =
            matches!(status, Some("PASSED" | "FAILED")).then_some(result.attempts.len());
        result.attempts.push(Attempt::new(id, outcome, reason));
    }
    if let Some(index) = pending_cleanup {
        result.attempts[index].cleanup = Some(Outcome::Unverified);
    }
}
