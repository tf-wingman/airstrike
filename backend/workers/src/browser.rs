//! The browser adapter receives a declarative case on stdin and the origin
//! grant from the operator's environment. It cannot select paths for evidence.

use std::{fs::OpenOptions, io::Read, path::Path};

use airstrike_model::Task;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    Invocation, Outcome, OutcomeState, WorkerFile, WorkerProfile, evidence::Evidence, process,
};

const SCREENSHOT: &str = "browser.png";
const MAX_SCREENSHOT: u64 = 8 * 1024 * 1024;

pub(crate) fn available(config: &crate::BrowserConfig) -> bool {
    process::executable(&config.node)
        && config.executable.is_file()
        && process::executable(&config.chromium)
}

pub(crate) async fn execute(
    profile: &WorkerProfile,
    req: &Invocation,
    cancel: CancellationToken,
    evidence: &Evidence,
) -> Outcome {
    let (
        Some(config),
        Task::Browser {
            url,
            steps,
            screenshot,
        },
    ) = (&profile.browser, &req.task)
    else {
        return Outcome::blocked("Missing browser grant");
    };
    if !available(config) {
        return Outcome::blocked("Browser runtime unavailable");
    }
    let Ok(work) = process::workspace() else {
        return Outcome::error("Could not create the browser workspace");
    };
    let input = json!({
        "url": url, "steps": steps, "screenshot": screenshot,
        "timeout_ms": req.timeout_ms.min(10_000)
    });
    let mut command = process::isolated(&config.node, work.path());
    command
        .arg(&config.executable)
        .env(
            "AIRSTRIKE_BROWSER_ORIGINS",
            json!(profile.allowed_origins).to_string(),
        )
        .env("AIRSTRIKE_CHROMIUM", &config.chromium);
    if let Some(dir) = &config.upload_dir {
        command.env("AIRSTRIKE_UPLOAD_DIR", dir);
    }
    if *screenshot {
        command.env("AIRSTRIKE_EVIDENCE_DIR", work.path());
    }
    // Node startup errors can include executable paths. Only forward validated
    // browser protocol records, never raw stdout or stderr.
    let silent = Evidence::new(std::iter::empty(), None).expect("empty policy");
    let raw = process::run(
        command,
        input.to_string().as_bytes(),
        work.path(),
        req.timeout_ms,
        cancel,
        &silent,
    )
    .await;

    let result = if raw.state != OutcomeState::Completed {
        Outcome {
            stdout: String::new(),
            stderr: String::new(),
            ..raw
        }
    } else {
        match receipt(raw, steps, *screenshot, work.path()) {
            Ok(result) => {
                evidence.log("stdout", &result.stdout);
                result
            }
            Err(_) => Outcome::error("Browser receipt or screenshot failed verification"),
        }
    };
    process::cleanup(work, result)
}

fn receipt(raw: Outcome, steps: &[Value], want_screenshot: bool, work: &Path) -> Result<Outcome> {
    let data: Value = serde_json::from_str(&raw.stdout)?;
    let Some(events) = data["steps"].as_array() else {
        anyhow::bail!("Missing events")
    };
    let Some(code) = data["code"].as_str() else {
        anyhow::bail!("Missing code")
    };
    ensure!(
        (1..=64).contains(&code.len())
            && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    );
    let status = data["status"].as_str();
    let mut result = match (raw.exit_code, status) {
        (Some(0), Some("pass")) => {
            ensure!(
                events.len() == steps.len() + 1
                    && events.iter().all(|event| event["status"] == "pass")
            );
            Outcome::completed()
        }
        (Some(1), Some("fail")) if !events.is_empty() => Outcome::completed(),
        (Some(2), Some("error")) if code == "cleanup_error" => Outcome::uncertain(code),
        (Some(2), Some("error")) => Outcome::error(code),
        (Some(3), Some("blocked")) => Outcome::blocked(code),
        _ => anyhow::bail!("Contradictory browser exit"),
    };
    ensure!(events.len() <= steps.len() + 1);
    for (i, event) in events.iter().enumerate() {
        ensure!(event["index"].as_u64() == Some(i as u64));
        if i == 0 {
            ensure!(event["op"] == "open");
        } else {
            ensure!(event["op"] == steps[i - 1]["op"] && event.get("id") == steps[i - 1].get("id"));
        }
    }
    if let Some(name) = data.get("screenshot") {
        ensure!(want_screenshot && name == SCREENSHOT);
        result.files.push(capture(work)?);
    } else {
        ensure!(!want_screenshot || result.state != OutcomeState::Completed);
    }
    result.exit_code = raw.exit_code;
    result.http_status = data["http_status"]
        .as_u64()
        .or_else(|| {
            events
                .iter()
                .rev()
                .find_map(|event| event["http_status"].as_u64())
        })
        .and_then(|status| u16::try_from(status).ok());
    result.stdout = raw.stdout;
    result.data = data;
    Ok(result)
}

fn capture(work: &Path) -> Result<WorkerFile> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(work.join(SCREENSHOT))?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= MAX_SCREENSHOT);
    let mut data = Vec::new();
    file.take(MAX_SCREENSHOT + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 == meta.len() && data.starts_with(b"\x89PNG\r\n\x1a\n"));
    Ok(WorkerFile {
        name: SCREENSHOT.into(),
        media_type: "image/png".into(),
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: &str, code: i32) -> Outcome {
        Outcome {
            stdout:json!({"status":status,"code":"example","steps":[{"index":0,"op":"open","status":status}]}).to_string(),
            exit_code:Some(code),
            ..Outcome::completed()
        }
    }

    #[test]
    fn distinguishes_product_failures_from_broken_or_blocked_browser_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let verify = |status, code| receipt(response(status, code), &[], false, dir.path());
        assert_eq!(verify("pass", 0).unwrap().state, OutcomeState::Completed);
        assert_eq!(verify("fail", 1).unwrap().state, OutcomeState::Completed);
        assert_eq!(verify("error", 2).unwrap().state, OutcomeState::Error);
        assert_eq!(verify("blocked", 3).unwrap().state, OutcomeState::Blocked);
        assert!(verify("blocked", 0).is_err());
        assert!(
            receipt(
                response("pass", 0),
                &[json!({"op":"visible"})],
                false,
                dir.path()
            )
            .is_err()
        );
        assert!(receipt(response("pass", 0), &[], true, dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_screenshot_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("other");
        std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
        std::os::unix::fs::symlink(file, dir.path().join(SCREENSHOT)).unwrap();
        assert!(capture(dir.path()).is_err());
    }
}
