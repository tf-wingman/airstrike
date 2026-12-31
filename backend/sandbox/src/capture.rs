//! Drain both pipes even after reaching the limit. Never let an optional
//! artifact obscure a verdict already captured from another source.

use super::{Invocation, Outcome};
use regex::Regex;
use std::{io::ErrorKind, path::Path, sync::LazyLock};
use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Default)]
pub(crate) struct Capture {
    text: String,
    truncated: bool,
    issue: Option<&'static str>,
}

/// Suppress common accidental disclosures and caller-provided literal values.
/// Credentials must stay out of the child even when this filter is in use.
pub fn scrub(mut text: String, values: &[String], truncated: bool) -> String {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ix)
        (?:\b[\w.-]*(?:password|passwd|secret|token|api[_-]?key|private[_-]?key|access[_-]?key)["']?\s*[:=]\s*)
          (?:"(?:[^"\\]|\\.)*(?:"|$)|'[^']*(?:'|$)|[^\s,;<>]+)
        | (?:\b(?:bearer|basic)\s+[\w./+=-]+)
        | (?:[a-z][\w.+-]*://[^/\s:@]+:[^/\s@]+(?:@|$))
        | (?:\b(?:gh[pousr]_|github_pat_|sk-|AKIA|xox[baprs]-)[\w-]{12,})
        | (?:-----BEGIN[^\n]*PRIVATE\sKEY-----(?s:.*?)(?:-----END[^\n]*PRIVATE\sKEY-----|$))
    "#).unwrap()
    });
    for value in values.iter().filter(|v| !v.is_empty()) {
        // A known value can straddle the capture boundary.
        if truncated {
            let max = value.len().min(text.len());
            if let Some(n) = (1..=max)
                .rev()
                .find(|&n| text.as_bytes().ends_with(&value.as_bytes()[..n]))
            {
                text.truncate(text.len() - n);
            }
        }
        text = text.replace(value, "[redacted]");
    }
    SECRET.replace_all(&text, "[redacted]").into_owned()
}

pub(crate) async fn read(mut reader: impl AsyncRead + Unpin, spec: &Invocation) -> Capture {
    let mut bytes = Vec::new();
    let mut buf = [0_u8; 16 * 1024];
    let mut capture = Capture::default();
    loop {
        let n = match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                capture.issue = Some("read interrupted");
                break;
            }
        };
        let keep = n.min(spec.max_bytes - bytes.len());
        bytes.extend_from_slice(&buf[..keep]);
        capture.truncated |= keep < n;
    }
    let text = String::from_utf8(bytes).unwrap_or_else(|err| {
        capture.issue = Some("invalid UTF-8");
        String::from_utf8_lossy(err.as_bytes()).into_owned()
    });
    capture.text = scrub(
        text,
        &spec.redact,
        capture.truncated || capture.issue.is_some(),
    );
    if capture.text.len() > spec.max_bytes {
        capture.truncated = true;
        capture
            .text
            .truncate(capture.text.floor_char_boundary(spec.max_bytes));
    }
    capture
}

impl Outcome {
    pub(crate) fn record(&mut self, name: &str, capture: Capture) -> String {
        self.truncated |= capture.truncated;
        if let Some(issue) = capture.issue {
            self.issues.push(format!("{name}: {issue}"));
        }
        capture.text
    }

    pub(crate) async fn collect(&mut self, dir: &Path, spec: &Invocation) {
        // The namespace has stopped. No producer can swap a checked entry.
        for name in &spec.outputs {
            let path = dir.join(name);
            let meta = match path.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Ok(meta) if meta.is_file() => meta,
                _ => {
                    self.issues.push(format!("{name}: expected a regular file"));
                    continue;
                }
            };
            if meta.len() > spec.max_bytes as u64 {
                self.truncated = true;
            }
            match tokio::fs::File::open(path).await {
                Ok(file) => {
                    let capture = read(file.take(spec.max_bytes as u64 + 1), spec).await;
                    let text = self.record(name, capture);
                    self.files.insert(name.clone(), text);
                }
                Err(_) => self.issues.push(format!("{name}: cannot read output")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_literals_and_common_credentials() {
        let data = r#"diagnostic ok
{"password":"sensitive value"}
POSTGRES_PASSWORD=hidden
Authorization: Bearer restricted
https://test:private@localhost/path
-----BEGIN PRIVATE KEY-----
example
-----END PRIVATE KEY-----
custom-literal
"#;
        let cleaned = scrub(data.into(), &["custom-literal".into()], false);
        assert!(cleaned.contains("diagnostic ok"));
        for value in [
            "sensitive",
            "hidden",
            "restricted",
            "private",
            "example",
            "custom",
        ] {
            assert!(!cleaned.contains(value));
        }
        assert_eq!(
            scrub("start:ABCDE".into(), &["ABCDEFG".into()], true),
            "start:"
        );
    }
}
