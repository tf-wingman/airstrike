//! Drain both pipes even after reaching the limit. Never let an optional
//! artifact obscure a verdict already captured from another source.

use super::{Invocation, Outcome, screenshot};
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
        // Playwright can embed a PNG body in its JSON stream. Only the
        // predeclared file channel is allowed to retain a screenshot.
        Regex::new(r#"(?ix)
        (?-i:iVBORw0KGgo[A-Za-z0-9+/_-]*={0,2})
        | (?P<label>\b[\w.-]*(?:password|passwd|secret|token|api[_-]?key|private[_-]?key|access[_-]?key)["']?\s*[:=]\s*)
          (?P<value>"(?:[^"\\]|\\.)*(?:"|$)|'[^']*(?:'|$)|[^:'"\s,;<>{}\[\]][^'"\s,;<>{}\[\]]*)
        | (?P<element><(?:password|passwd|secret|token|api[_-]?key|private[_-]?key|access[_-]?key)>)[^<]+
        | (?P<header>\b(?:proxy[-_])?authorization["']?\s*[:=]\s*["']?)(?:(?:token|bearer|basic)\s+)?(?:<[^<>\s]*>|[^"'\s,;<>]+)
        | (?:\bbearer\s+[\w./+=-]+|\bbasic\s+[\w./+=-]{5,})
        | (?:[a-z][\w.+-]*://(?:[^/\s@"']+@|[^/\s:@]+:[^/\s@]+$))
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
    SECRET
        .replace_all(&text, |matched: &regex::Captures<'_>| {
            // Preserve the surrounding JSON or XML. Other observations on this
            // same line may still carry useful native results.
            if let Some(label) = matched.name("label") {
                let label = label.as_str();
                let quote = if label.contains('"') || matched["value"].starts_with('"') {
                    "\""
                } else if matched["value"].starts_with('\'') {
                    "'"
                } else {
                    ""
                };
                format!("{label}{quote}[redacted]{quote}")
            } else if let Some(prefix) = matched.name("element").or_else(|| matched.name("header"))
            {
                format!("{}[redacted]", prefix.as_str())
            } else {
                "[redacted]".to_owned()
            }
        })
        .into_owned()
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

fn regular(meta: std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    meta.is_file()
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
        // Inspect the opened file itself. A producer can leave a link, FIFO
        // or socket where the adapter expects ordinary text.
        let mut open = std::fs::OpenOptions::new();
        open.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        for name in &spec.outputs {
            match open.open(dir.join(name)) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Ok(file) if file.metadata().is_ok_and(regular) => {
                    if screenshot::is_screenshot(name) {
                        match screenshot::capture(file, spec.max_bytes).await {
                            Ok(data) => {
                                self.files.insert(name.clone(), data);
                            }
                            Err(_) => self
                                .issues
                                .push(format!("{name}: invalid or oversized screenshot")),
                        }
                        continue;
                    }
                    let file = tokio::fs::File::from_std(file);
                    let capture = read(file.take(spec.max_bytes as u64 + 1), spec).await;
                    let text = self.record(name, capture);
                    self.files.insert(name.clone(), text);
                }
                _ => self.issues.push(format!("{name}: expected a regular file")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_adjacent_observations_and_native_ids_when_filtering() {
        let input = r#"{"token":"sensitive","status":"failed","name":"test_token::case"}
{"secret":123,"message":"diagnostic password=hidden","ok":false}
{"contentType":"image/png","body":"iVBORw0KGgoAAAANSUhEUgAAA+/_-==","name":"screenshot"}
<testcase password="masked"><token>hidden</token><failure/></testcase>"#;
        let expected = r#"{"token":"[redacted]","status":"failed","name":"test_token::case"}
{"secret":"[redacted]","message":"diagnostic password=[redacted]","ok":false}
{"contentType":"image/png","body":"[redacted]","name":"screenshot"}
<testcase password="[redacted]"><token>[redacted]</token><failure/></testcase>"#;
        assert_eq!(scrub(input.into(), &[], false), expected);
    }

    #[test]
    fn remove_literals_and_common_credentials() {
        let data = r#"diagnostic ok
{"password":"sensitive value"}
POSTGRES_PASSWORD=hidden
Authorization: Bearer restricted
Authorization: Token <example-token>
Proxy-Authorization: Basic sample-auth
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
            "sample-auth",
            "example-token",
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
