//! One redaction policy for live logs, durable receipts and remote results.
//! Screenshots are opaque sensitive attachments, never written into log text.

use std::{
    borrow::Cow,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, ensure};
use regex::Regex;
use serde_json::Value;
use tokio::sync::mpsc::Sender;

use crate::{Outcome, OutcomeState, WorkerLog};

pub(crate) const MAX_TEXT: usize = 64 * 1024;
pub(crate) const MAX_FRAME: usize = 4096;
const MASK: &str = "[redacted]";

static SENSITIVE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(authorization|cookie|password|passwd|secret|token|signature|api[-_]?key|access[-_]?key|private[-_]?key|credential|^sig$)").unwrap()
});

static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    // Discard the rest of a line containing an assignment. Quoted cookie
    // values and signatures can themselves contain separators and spaces.
    Regex::new(r#"(?ix)
        \b[\w.-]*(?:authorization|cookie|password|passwd|secret|token|signature|credential|sig|api[-_]?key|access[-_]?key|private[-_]?key)["']?\s*[:=].*
        |\b(?:basic|bearer)\s+\S+
        |[a-z][a-z0-9+.-]*://[^/\s@]+@
        |(?s:-----BEGIN\x20(?:[A-Z]+\x20)*PRIVATE\x20KEY-----.*?(?:-----END\x20(?:[A-Z]+\x20)*PRIVATE\x20KEY-----|\z))
        |\b(?:sk-|gh[pousr]_|github_pat_)[a-z0-9_\-]{12,}
    "#).unwrap()
});

static KEY_BEGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)-----BEGIN (?:[A-Z]+ )*PRIVATE KEY-----").unwrap());
static KEY_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)-----END (?:[A-Z]+ )*PRIVATE KEY-----").unwrap());

/// Mask common credential fields and inline signatures in bounded log or
/// message text. This is defense in depth. Keep secrets out of prompts and
/// use a worker profile's explicit redaction list for known secret values.
pub fn sanitize_text(input: &str) -> String {
    Evidence {
        literals: None,
        channel: None,
        gap: AtomicBool::new(false),
    }
    .text(input)
}

pub(crate) struct Evidence {
    literals: Option<Regex>,
    channel: Option<Sender<WorkerLog>>,
    gap: AtomicBool,
}

/// A remote frame boundary can split a credential. A PEM block can span
/// multiple writes even when each write contains whole lines.
pub(crate) struct LiveStream<'a> {
    evidence: &'a Evidence,
    stream: &'static str,
    pending: String,
    in_key: bool,
    overflow: bool,
}

impl LiveStream<'_> {
    pub(crate) fn push(&mut self, text: &str) {
        if self.overflow {
            return;
        }
        if self.pending.len() + text.len() > MAX_TEXT {
            self.overflow = true;
            self.evidence.gap.store(true, Ordering::Relaxed);
            self.pending.clear();
            return;
        }
        if self.pending.is_empty() && text.ends_with('\n') {
            self.release(text);
            return;
        }
        self.pending.push_str(text);
        if let Some(end) = self.pending.rfind('\n') {
            let tail = self.pending.split_off(end + 1);
            let complete = std::mem::replace(&mut self.pending, tail);
            self.release(&complete);
        }
    }

    pub(crate) fn finish(mut self) {
        let tail = std::mem::take(&mut self.pending);
        if !tail.is_empty() {
            self.release(&tail);
        }
    }

    fn release(&mut self, text: &str) {
        if !self.in_key && !KEY_BEGIN.is_match(text) {
            self.evidence.log(self.stream, text);
            return;
        }
        for line in text.split_inclusive('\n') {
            if KEY_BEGIN.is_match(line) {
                self.in_key = true;
                self.evidence.log(self.stream, MASK);
            }
            if self.in_key {
                self.in_key = !KEY_END.is_match(line);
            } else {
                self.evidence.log(self.stream, line);
            }
        }
    }
}

impl Evidence {
    pub(crate) fn safe_input(&self, input: &str) -> bool {
        !input.to_ascii_lowercase().contains(MASK) && self.text(input) == input
    }

    pub(crate) fn live(&self, stream: &'static str) -> LiveStream<'_> {
        LiveStream {
            evidence: self,
            stream,
            pending: String::new(),
            in_key: false,
            overflow: false,
        }
    }

    pub(crate) fn new<'a>(
        secrets: impl Iterator<Item = &'a String>,
        channel: Option<Sender<WorkerLog>>,
    ) -> Result<Self> {
        let mut parts: Vec<_> = secrets
            .flat_map(|s| s.lines())
            .filter(|line| !line.is_empty())
            .collect();
        ensure!(
            parts.len() <= 1024 && parts.iter().map(|p| p.len()).sum::<usize>() <= MAX_TEXT,
            "Too many worker redaction values"
        );
        parts.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        let literals = if parts.is_empty() {
            None
        } else {
            let pattern = parts
                .into_iter()
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join("|");
            // Regex diagnostics include the pattern. Never expose it.
            Some(
                Regex::new(&pattern)
                    .map_err(|_| anyhow::anyhow!("Invalid worker redaction policy"))?,
            )
        };
        Ok(Self {
            literals,
            channel,
            gap: AtomicBool::new(false),
        })
    }

    pub(crate) fn account_for_logs(&self, outcome: &mut Outcome) {
        if self.gap.load(Ordering::Relaxed) {
            outcome.note_log_gap();
        }
    }

    fn plain(&self, input: &str) -> String {
        let masked = match &self.literals {
            Some(literals) => literals.replace_all(input, MASK),
            None => Cow::Borrowed(input),
        };
        CREDENTIAL
            .replace_all(&masked, MASK)
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t' | '\r'))
            .collect()
    }

    fn structured(&self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, mut child) in std::mem::take(map) {
                    if SENSITIVE_KEY.is_match(&key) {
                        child = Value::String(MASK.into());
                    } else {
                        self.structured(&mut child);
                    }
                    map.insert(self.plain(&key), child);
                }
            }
            Value::Array(array) => array.iter_mut().for_each(|v| self.structured(v)),
            Value::String(text) => *text = self.plain(text),
            Value::Number(_) | Value::Bool(_)
                if self
                    .literals
                    .as_ref()
                    .is_some_and(|literals| literals.is_match(&value.to_string())) =>
            {
                *value = Value::String(MASK.into());
            }
            _ => {}
        }
    }

    fn text(&self, input: &str) -> String {
        if input.trim_start().starts_with(['{', '[', '"'])
            && let Ok(mut value) = serde_json::from_str::<Value>(input)
        {
            let original = value.clone();
            self.structured(&mut value);
            if original != value {
                return value.to_string();
            }
            // Keep exact whitespace for tests asserting the wire response.
            return input.into();
        }
        self.plain(input)
    }

    pub(crate) fn sanitize(&self, outcome: &mut Outcome) {
        outcome.stdout = self.text(&outcome.stdout);
        outcome.stderr = self.text(&outcome.stderr);
        outcome.message = self.plain(&outcome.message);
        self.structured(&mut outcome.data);
        if outcome.stdout.len() > MAX_TEXT || outcome.stderr.len() > MAX_TEXT {
            if outcome.state == OutcomeState::Completed {
                outcome.state = OutcomeState::Error;
                outcome.message = "Evidence exceeds 64 KiB after redaction".into();
            }
            for stream in [&mut outcome.stdout, &mut outcome.stderr] {
                stream.truncate(stream.floor_char_boundary(MAX_TEXT));
            }
        }
    }

    /// Call with complete lines. Never release a prefix of an unfinished secret.
    pub(crate) fn log(&self, stream: &str, text: &str) {
        let Some(channel) = &self.channel else { return };
        if !matches!(stream, "stdout" | "stderr" | "status") {
            return;
        }
        let masked = self.text(text);
        if masked.len() > MAX_TEXT {
            self.gap.store(true, Ordering::Relaxed);
        }
        let mut rest = &masked[..masked.floor_char_boundary(MAX_TEXT)];
        while !rest.is_empty() {
            let (chunk, tail) = rest.split_at(rest.floor_char_boundary(MAX_FRAME));
            // Output pipes must drain even if no client is listening. A full
            // live feed drops frames. The final receipt retains the evidence.
            if channel
                .try_send(WorkerLog {
                    stream: stream.into(),
                    text: chunk.into(),
                })
                .is_err()
            {
                self.gap.store(true, Ordering::Relaxed);
                break;
            }
            rest = tail;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_filter_covers_inline_credentials_and_keys() {
        for input in [
            "OPENAI_API_KEY=hidden",
            "postgres://db:windows@db.example.com/service?password=hidden",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nhidden\n-----END OPENSSH PRIVATE KEY-----",
            r#"{"service":{"access_token":"hidden"}}"#,
        ] {
            let safe = sanitize_text(input);
            assert!(!safe.contains("hidden") && !safe.contains("windows"));
        }
        assert_eq!(sanitize_text("Job 5 completed"), "Job 5 completed");
    }

    #[test]
    fn removes_signatures_nested_credentials_and_declared_literals() {
        let secrets = ["private".into(), "private-long".into()];
        let evidence = Evidence::new(secrets.iter(), None).unwrap();
        let mut outcome = Outcome::completed();
        outcome.data = json!({"rows":[{"secret":"hidden","label":"private-long","ok":true}], "password":["hidden"]});
        outcome.stdout = outcome.data.to_string();
        outcome.stderr = "Authorization: Bearer hidden\n?X-Amz-Signature=hidden&x=1\npassword = hidden\nused private-long\n".into();
        evidence.sanitize(&mut outcome);
        let json = serde_json::to_string(&outcome).unwrap();
        for fragment in ["hidden", "private", "-long"] {
            assert!(!json.contains(fragment), "{json}");
        }
        assert_eq!(outcome.data["rows"][0]["ok"], true);
        assert_eq!(
            serde_json::from_str::<Value>(&outcome.stdout).unwrap(),
            outcome.data
        );
        assert_eq!(evidence.text(r#"{ "id": 1 }"#), r#"{ "id": 1 }"#);
    }

    #[test]
    fn live_log_chunks_are_utf8_bounded_and_never_wait_on_a_full_queue() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let evidence = Evidence::new(std::iter::empty(), Some(sender)).unwrap();
        evidence.log("stdout", &"🟡".repeat(3000));
        evidence.log("stderr", "hidden");
        let first = receiver.try_recv().unwrap();
        assert_eq!(first.text.len(), 4096);
        assert_eq!(first.stream, "stdout");
        assert!(receiver.try_recv().is_err());
        evidence.log("status", "Bearer hidden");
        assert_eq!(receiver.try_recv().unwrap().text, MASK);
    }

    #[test]
    fn live_stream_reassembles_credentials_and_suppresses_multiline_private_keys() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
        let secrets = ["sensitive".into()];
        let evidence = Evidence::new(secrets.iter(), Some(sender)).unwrap();
        let mut stream = evidence.live("stdout");
        for part in [
            "hello\nsens",
            "itive\n-----BEGIN PRIVATE KEY-----\n",
            "hidden\n",
            "-----END PRIVATE KEY-----\n",
            "done",
        ] {
            stream.push(part);
        }
        stream.finish();
        let mut lines = String::new();
        while let Ok(frame) = receiver.try_recv() {
            lines.push_str(&frame.text);
        }
        assert_eq!(lines, "hello\n[redacted]\n[redacted]done");
    }
}
