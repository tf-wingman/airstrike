//! One redaction policy for live logs, durable receipts and remote results.
//! Screenshots are opaque sensitive attachments, never written into log text.

use std::{
    borrow::Cow,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use airstrike_model::strict_json;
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

#[derive(Default)]
struct Filtered {
    text: String,
    ambiguous: bool,
}

impl Filtered {
    fn withheld(input: &str) -> Self {
        let mut text = MASK.to_owned();
        text.extend(input.chars().filter(|c| matches!(c, '\r' | '\n')));
        Self {
            text,
            ambiguous: true,
        }
    }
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
    /// Bytes are immutable. If an installed literal occurs anywhere, including
    /// next to an invalid UTF-8 sequence, withhold the entire file.
    pub(crate) fn safe_file(&self, data: &[u8]) -> bool {
        self.literals.as_ref().is_none_or(|literals| {
            regex::bytes::Regex::new(literals.as_str()).is_ok_and(|mask| !mask.is_match(data))
        })
    }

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

    fn structured(&self, value: &mut Value) -> bool {
        match value {
            Value::Object(map) => {
                for (key, mut child) in std::mem::take(map) {
                    if SENSITIVE_KEY.is_match(&key) {
                        child = Value::String(MASK.into());
                    } else if !self.structured(&mut child) {
                        return false;
                    }
                    // Two different decoded keys can collapse to the same
                    // name when their literal secrets are replaced.
                    if key.contains('\0') || map.insert(self.plain(&key), child).is_some() {
                        return false;
                    }
                }
            }
            Value::Array(array) => return array.iter_mut().all(|v| self.structured(v)),
            Value::String(text) if text.contains('\0') => return false,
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
        true
    }

    fn record(&self, input: &str) -> Option<Filtered> {
        let body = input.trim_matches([' ', '\t', '\n', '\r']);
        if !matches!(
            body.as_bytes().first(),
            Some(b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n')
        ) {
            return None;
        }
        let mut value = match strict_json(body) {
            Ok(value) => value,
            // A duplicate in the first of several records can be detected
            // before the decoder reaches the line break. Check framing only.
            Err(err)
                if err.is_data()
                    && (!body.contains('\n')
                        || serde_json::from_str::<serde::de::IgnoredAny>(body).is_ok()) =>
            {
                return Some(Filtered::withheld(input));
            }
            Err(_) => return None,
        };
        let original = value.clone();
        if !self.structured(&mut value) {
            return Some(Filtered::withheld(input));
        }
        let text = if original == value {
            input.to_owned()
        } else {
            // Preserve the original record delimiter, including CRLF and
            // leading or trailing blank lines. Only replace the JSON value.
            input.replacen(body, &value.to_string(), 1)
        };
        Some(Filtered {
            text,
            ambiguous: false,
        })
    }

    fn filter(&self, input: &str) -> Filtered {
        // Try a single document first so formatted objects remain structured.
        if let Some(record) = self.record(input) {
            return record;
        }
        if !input.contains('\n') {
            return Filtered {
                text: self.plain(input),
                ambiguous: false,
            };
        }
        let mut result = Filtered::default();
        let mut start = 0;
        let mut offset = 0;
        let mut in_key = false;
        for line in input.split_inclusive('\n') {
            // Leave adjacent plain-text lines together for multiline secrets.
            if !in_key && let Some(record) = self.record(line) {
                if start < offset {
                    result.text.push_str(&self.plain(&input[start..offset]));
                }
                result.text.push_str(&record.text);
                result.ambiguous |= record.ambiguous;
                start = offset + line.len();
            } else {
                in_key = (in_key || KEY_BEGIN.is_match(line)) && !KEY_END.is_match(line);
            }
            offset += line.len();
        }
        if start < input.len() {
            result.text.push_str(&self.plain(&input[start..]));
        }
        result
    }

    fn text(&self, input: &str) -> String {
        self.filter(input).text
    }

    pub(crate) fn sanitize(&self, outcome: &mut Outcome) {
        let stdout = self.filter(&outcome.stdout);
        let stderr = self.filter(&outcome.stderr);
        outcome.stdout = stdout.text;
        outcome.stderr = stderr.text;
        outcome.message = self.text(&outcome.message);
        if stdout.ambiguous || stderr.ambiguous || !self.structured(&mut outcome.data) {
            // Discard any already-decoded last-key-wins representation too.
            outcome.data = Value::Null;
            if outcome.state == OutcomeState::Completed {
                outcome.state = OutcomeState::Error;
            }
            if !outcome.message.is_empty() {
                outcome.message.push(' ');
            }
            outcome
                .message
                .push_str("Invalid or ambiguous JSON evidence withheld.");
        }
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
    fn json_lines_keep_delimiters_and_mask_decoded_keys_and_values() {
        let secrets = ["hidden".into()];
        let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
        let policy = Evidence::new(secrets.iter(), Some(sender)).unwrap();
        let input = concat!(
            "  {\"tok\\u0065n\":\"one\"}\r\n",
            "{\"rows\":[{\"value\":\"hidd\\u0065n\"}]}\n",
            "{\"id\": 3}\r\n",
            "\"\\u0068idden\"\n"
        );
        let expected = concat!(
            "  {\"token\":\"[redacted]\"}\r\n",
            "{\"rows\":[{\"value\":\"[redacted]\"}]}\n",
            "{\"id\": 3}\r\n",
            "\"[redacted]\"\n"
        );
        let mut result = Outcome::completed();
        result.stdout = input.into();
        result.stderr = format!("plain\n{input}\nend");
        policy.sanitize(&mut result);
        assert_eq!(result.state, OutcomeState::Completed);
        assert_eq!(result.stdout, expected);
        assert_eq!(result.stderr, format!("plain\n{expected}\nend"));
        assert_eq!(policy.text(&result.stdout), expected);
        assert!(!policy.safe_input(input));
        let mut live = policy.live("stderr");
        for fragment in input.as_bytes().chunks(39) {
            live.push(std::str::from_utf8(fragment).unwrap());
        }
        live.finish();
        let mut frames = String::new();
        while let Ok(log) = receiver.try_recv() {
            frames.push_str(&log.text);
        }
        assert_eq!(frames, expected);
    }

    #[test]
    fn ambiguous_records_are_withheld_before_normalization_or_scoring() {
        let secrets = ["alpha".into(), "beta".into()];
        let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
        let policy = Evidence::new(secrets.iter(), Some(sender)).unwrap();
        for row in [
            r#"{"name":"unsafe","\u006eame":"hidden","api_key":"unsafe"}"#,
            r#"{"nested":[{"name":"unsafe","name":"hidden"}]}"#,
            r#"{"alpha":"unsafe","beta":"hidden"}"#,
        ] {
            let input = format!("{row}\r\n{{\"ok\":true}}\n");
            let mut result = Outcome::completed();
            result.data = serde_json::from_str(row).unwrap();
            result.stdout = input.clone();
            result.stderr = row.into();
            policy.sanitize(&mut result);
            assert_eq!(result.state, OutcomeState::Error);
            assert_eq!(result.stdout, "[redacted]\r\n{\"ok\":true}\n");
            assert_eq!(result.stderr, MASK);
            assert!(result.data.is_null());
            assert!(result.message.contains("ambiguous JSON"));
            policy.log("stdout", &input);
            assert_eq!(receiver.try_recv().unwrap().text, result.stdout);
            assert!(!policy.safe_input(&input));

            let mut uncertain = Outcome::uncertain("Interrupted");
            uncertain.stderr = row.into();
            policy.sanitize(&mut uncertain);
            assert_eq!(uncertain.state, OutcomeState::Uncertain);
            assert!(uncertain.message.starts_with("Interrupted"));
        }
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
