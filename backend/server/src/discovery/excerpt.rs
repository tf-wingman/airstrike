//! Send only evidence from a vetted text sample. Omit a suspect file in
//! full so a continuation line cannot expose part of a credential.

use std::{path::PathBuf, sync::LazyLock};

use airstrike_workers::sanitize_text;
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::selection::{Candidate, Kind};

static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?ix)
        (?:passw(?:or)?d|secret|credentials?|api[-_]?key|auth[-_]?token|database[-_]?url|access[-_]?key)
        [\w.-]*["']?\s*[:=]
        |--(?:password|api-key|token|secret|credentials?)\s+
        |\b(?:AKIA|ASIA)[A-Z0-9]{16}\b
        |\b(?:xox[baprs]-|eyJ[A-Z0-9_-]+\.)[A-Z0-9_-]{10,}
        |-----BEGIN\s+
        |[\x{202a}-\x{202e}\x{2066}-\x{2069}]
    "#).unwrap()
});

static SURFACE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?ix)
        ^(?:pub\b|export\b|(?:async\s+)?(?:def|fn|function)\b|(?:class|interface|type|func|public)\b)
        |\b(?:route|describe|test|it|main)\s*\(
        |\b(?:build|install|run|test|start|dependencies|scripts|usage|quickstart|examples?)\b
    "#).unwrap()
});

#[derive(Serialize)]
pub(super) struct Excerpt {
    pub path: PathBuf,
    kind: Kind,
    language: &'static str,
    pub sha256: String,
    pub bytes: usize,
    abridged: bool,
    lines: Vec<(usize, String)>,
}

fn safe(value: &str) -> bool {
    !SENSITIVE.is_match(value) && sanitize_text(value) == value
}

pub(super) fn sample(candidate: Candidate, source: &str) -> Option<Excerpt> {
    if !safe(candidate.path.to_str()?) || !safe(source) {
        return None;
    }
    let mut lines: Vec<_> = source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.trim();
            (!line.is_empty()).then_some((index + 1, line))
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    // Select useful declarations even after a long copyright header. Preserve
    // their original line numbers for citations and order them as written.
    lines.sort_by_cached_key(|(_, text)| !SURFACE.is_match(text));
    let mut abridged = lines.len() > 20;
    let mut remaining = 1200;
    let mut selected = Vec::new();
    for (number, text) in lines.into_iter().take(20) {
        let cutoff = text.floor_char_boundary(remaining.min(240));
        if cutoff == 0 {
            abridged = true;
            break;
        }
        abridged |= cutoff < text.len();
        selected.push((number, text[..cutoff].to_owned()));
        remaining -= cutoff;
    }
    selected.sort_by_key(|(number, _)| *number);
    Some(Excerpt {
        path: candidate.path,
        kind: candidate.kind,
        language: candidate.language,
        sha256: hex::encode(Sha256::digest(source.as_bytes())),
        bytes: source.len(),
        abridged,
        lines: selected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Candidate {
        Candidate {
            path: "lib.rs".into(),
            kind: Kind::Interface,
            language: "Rust",
        }
    }

    #[test]
    fn skip_whole_files_with_credentials_even_outside_the_excerpt() {
        for sensitive in [
            "DATABASE_URL =\n next_line",
            "Authorization: Bearer fake",
            "--password value",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "aws_access_key_id = abc",
            "const API_KEY: &str = \"placeholder\";",
        ] {
            let input = format!("{}\n{sensitive}", "pub fn normal() {}\n".repeat(30));
            assert!(sample(source(), &input).is_none());
        }
    }

    #[test]
    fn cite_original_lines_and_bound_multibyte_text() {
        let input = format!("{}pub fn demo() {{}}", "字".repeat(500) + "\n");
        let output = sample(source(), &input).unwrap();
        assert!(output.abridged);
        assert_eq!(output.lines[0].1.len(), 240);
        assert_eq!(output.lines[1], (2, "pub fn demo() {}".to_owned()));
    }
}
