//! Apply the same evidence filter to indexing and later excerpt reads.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

pub(crate) struct Evidence {
    pub text: String,
    pub masked_tests: bool,
    /// Zero-based span from the first to the last withheld credential line.
    pub masked_secrets: Option<Range<usize>>,
}

/// Redact credential-like lines from a text excerpt. Select permitted fields
/// before calling this function. It cannot identify arbitrary sensitive prose.
pub fn redact(text: &str) -> String {
    let filtered = filter(text, "text", false);
    if filtered.masked_secrets.is_none() {
        return text.to_owned();
    }
    let mut result = text
        .lines()
        .zip(filtered.text.lines())
        .map(|(original, safe)| {
            if !original.is_empty() && safe.is_empty() {
                "[redacted]"
            } else {
                safe
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') {
        result.push('\n');
    }
    result
}

pub(crate) fn filter(source: &str, lang: &str, blind: bool) -> Evidence {
    static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?ix)
        (?:\b(?:[\w.-]*?(?:password|passwd|secret|token|api[_-]?key|private[_-]?key|access[_-]?key|authorization))["']?\s*(?::[^;=]{1,64})?[:=]\s*(?:r\x23*)?["'`])
        | (?:[a-z][\w.+-]*://[^/\s@]+@)
        | (?:\b(?:proxy[-_])?authorization["']?\s*[:=]\s*\S)
        | (?:\bbearer\s+\S+)
        | (?:\b(?:gh[pousr]_|github_pat_|sk-|AKIA|xox[baprs]-)[\w-]{12,})
        | (?:-----BEGIN[\w\s]*PRIVATE\sKEY-----)"#
    ).unwrap()
    });
    static BASIC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bbasic\s+([A-Z0-9+/]{4,}={0,2})").unwrap());
    static BARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i)\b[\w.-]*(?:password|passwd|secret|token|api[_-]?key|private[_-]?key|access[_-]?key)["']?\s*(?:[:=]|\bis\b)\s*(?:\S|$)"#
    ).unwrap()
    });
    let mut text = source.to_owned();
    let mut masked_tests = false;
    if blind && lang == "rust" && (source.contains("test") || source.contains("bench")) {
        // Token groups preserve braces inside strings and comments. Keep original
        // line numbers, including when production code follows an inline module.
        match source.parse::<TokenStream>() {
            Ok(stream) => {
                let mut spans = Vec::new();
                rust_tests(stream, &mut spans);
                for range in spans.into_iter().rev() {
                    let blank = text[range.clone()]
                        .chars()
                        .map(|c| if c == '\n' { '\n' } else { ' ' })
                        .collect::<String>();
                    text.replace_range(range, &blank);
                    masked_tests = true;
                }
            }
            Err(_) => {
                // A malformed candidate cannot be split safely.
                text.clear();
                masked_tests = true;
            }
        }
    }
    let mut clean = String::with_capacity(text.len());
    let mut masked_secrets = None;
    let mut block_end: Option<&str> = None;
    let mut block_indent = None;
    let mut hide_tail = false;
    let mut in_doc_test = false;
    let mut in_test_table = false;
    static TEST_SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""(?:test(?:[:.-][^"]*)?|e2e|jest|vitest|mocha|cypress|playwright)"\s*:"#)
            .unwrap()
    });
    let config = matches!(
        lang,
        "yaml" | "toml" | "json" | "config" | "shell" | "build" | "unknown" | "text"
    );
    for (n, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(end) = block_end {
            masked_secrets.get_or_insert(n..n).end = n + 1;
            if trimmed.contains(end) {
                block_end = None;
            }
            clean.push('\n');
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if block_indent.is_some_and(|base| trimmed.is_empty() || indent > base) {
            masked_secrets.get_or_insert(n..n).end = n + 1;
            clean.push('\n');
            continue;
        }
        block_indent = None;
        if blind {
            if lang == "rust" && (trimmed.starts_with("///") || trimmed.starts_with("//!")) {
                if trimmed.contains("```") {
                    in_doc_test = !in_doc_test;
                    masked_tests = true;
                    clean.push('\n');
                    continue;
                }
            } else {
                in_doc_test = false;
            }
            if lang == "toml" && trimmed.starts_with('[') && trimmed.contains(']') {
                let table = trimmed
                    .split(']')
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches('[');
                in_test_table = matches!(table, "test" | "bench")
                    || table.ends_with("dev-dependencies")
                    || table.starts_with("tool.pytest");
            }
            let test_script = lang == "json" && TEST_SCRIPT.is_match(trimmed);
            hide_tail |=
                inline_test(trimmed, lang) || (test_script && trimmed.ends_with(['{', '[']));
            if hide_tail || in_doc_test || in_test_table || test_script {
                clean.push('\n');
                masked_tests = true;
                continue;
            }
        }
        let basic = BASIC.captures_iter(line).any(|capture| {
            let value = &capture[1];
            value.len().is_multiple_of(4) && value.bytes().any(|c| !c.is_ascii_lowercase())
        });
        if basic || CREDENTIAL.is_match(line) || (config && BARE.is_match(line)) {
            masked_secrets.get_or_insert(n..n).end = n + 1;
            if trimmed.contains("-----BEGIN") && trimmed.contains("PRIVATE KEY-----") {
                block_end = Some("-----END");
            } else if config
                && trimmed
                    .trim_end_matches(['-', '+'])
                    .ends_with([':', '|', '>', '='])
            {
                block_indent = Some(indent);
            } else {
                block_end = ["\"\"\"", "'''", "`"]
                    .into_iter()
                    .find(|marker| trimmed.matches(marker).count() % 2 == 1);
            }
        } else {
            clean.push_str(line);
        }
        clean.push('\n');
    }
    Evidence {
        text: clean,
        masked_tests,
        masked_secrets,
    }
}

fn inline_test(line: &str, lang: &str) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?x)
        ^(?:
           (?:async\s+)?def\s+test\w*\s*\( | class\s+Test\w*\s*[:(]
           | @(?:(?:pytest|unittest|hypothesis)\.|Test\b|ParameterizedTest\b)
           | (?:import\s+(?:pytest|unittest|doctest)\b|from\s+(?:pytest|unittest|hypothesis)\s+import)
           | (?:TEST(?:_F|_P)?|BOOST_AUTO_TEST_CASE)\s*\(
           | (?:it|describe|test|suite)(?:[.][\w.]+)?\s*\(
           | (?:if\s*\(\s*import\.meta\.vitest)
           | (?:import.*?from\s*["'](?:@playwright/test|vitest|@jest/globals|node:test|bun:test)["'])
           | (?:func\s+(?:Test|Benchmark|Fuzz)\w+\s*\()
           | (?:\x23\s*(?:if|ifdef)\s+(?:UNIT_)?TESTS?\b)
           | (?:>>>\s)
        )"#
    ).unwrap()
    });
    static TEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i)^(?:\x23+\s+.*\b(?:testing|tests?|test suites?)\b|>>>\s|\.{2}\s+(?:doctest|testcode)::)"#
    ).unwrap()
    });
    match lang {
        "rust" => false,
        "text" => TEXT.is_match(line) || CODE.is_match(line),
        _ => CODE.is_match(line),
    }
}

fn rust_tests(tokens: TokenStream, out: &mut Vec<Range<usize>>) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        let omit = match (&tokens[i], tokens.get(i + 1)) {
            (TokenTree::Punct(hash), Some(TokenTree::Group(attr)))
                if hash.as_char() == '#' && attr.delimiter() == Delimiter::Bracket =>
            {
                let a = attr.stream().to_string().replace(' ', "");
                let name = a
                    .split('(')
                    .next()
                    .unwrap_or_default()
                    .rsplit("::")
                    .next()
                    .unwrap_or_default();
                matches!(
                    name,
                    "test" | "bench" | "rstest" | "test_case" | "quickcheck" | "proptest"
                ) || (a.starts_with("cfg") && a.contains("test") && !a.contains("not(test)"))
            }
            (TokenTree::Ident(name), Some(next)) => {
                (name == "mod"
                    && matches!(next, TokenTree::Ident(m) if m == "tests" || m == "test"))
                    || ((name == "proptest" || name == "quickcheck")
                        && matches!(next, TokenTree::Punct(p) if p.as_char() == '!'))
            }
            _ => false,
        };
        if omit {
            let start = tokens[i].span().byte_range().start;
            while i + 1 < tokens.len()
                && !matches!(&tokens[i], TokenTree::Group(g) if g.delimiter() == Delimiter::Brace)
                && !matches!(&tokens[i], TokenTree::Punct(p) if p.as_char() == ';')
            {
                i += 1;
            }
            out.push(start..tokens[i].span().byte_range().end);
        } else if let TokenTree::Group(group) = &tokens[i] {
            rust_tests(group.stream(), out);
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_redaction_preserves_unrelated_lines() {
        let input = concat!(
            "Use the UI.\n",
            "password is never-forward-this\n",
            "api_key = 'never-forward-this'\n",
            "postgres://demo:never-forward-this@localhost/sample\n",
            "-----BEGIN PRIVATE KEY-----\n",
            "never-forward-this\n",
            "-----END PRIVATE KEY-----\n",
            "Keep this line."
        );
        let output = redact(input);
        assert_eq!(output.matches("[redacted]").count(), 6);
        assert!(!output.contains("never-forward-this"));
        assert!(output.starts_with("Use the UI.\n"));
        assert!(output.ends_with("Keep this line."));
        assert_eq!(redact("no secret here\n"), "no secret here\n");
    }

    #[test]
    fn masks_http_authentication_headers_without_hiding_product_variables() {
        for text in [
            "Authorization: Basic fake-value",
            "aUtHoRiZaTiOn: Token fake-value",
            "Proxy-Authorization: opaque",
            "Basic ZmFrZTpmYWtl",
            "Bearer fake-value",
            "Authorization: Token <fake-value>",
        ] {
            assert_eq!(redact(text), "[redacted]");
        }
        for prose in ["Basic access", "Basic checks", "Basic authentication"] {
            assert_eq!(redact(prose), prose);
        }
        let code = "pub fn login(password: &str) { let password = password.trim(); }";
        assert_eq!(filter(code, "rust", true).text.trim(), code);
    }

    #[test]
    fn multiline_credentials_do_not_leak_through_the_next_line() {
        let config =
            "api_key: |-\n  first\n  second\nmode: safe\npassword: \n  nested\npublic: yes";
        assert_eq!(
            redact(config),
            "[redacted]\n[redacted]\n[redacted]\nmode: safe\n[redacted]\n[redacted]\npublic: yes"
        );
        let code = "token = '''\nprivate content\n'''\nprint('ready')";
        let safe = filter(code, "python", true);
        assert_eq!(safe.text, "\n\n\nprint('ready')\n");
    }

    #[test]
    fn rust_inline_modules_and_attributes_are_removed_at_token_boundaries() {
        let source = r#"/// ü
pub fn original() {}
#[cfg(test)]
mod tests { fn hidden() { println!("}}"); } }
#[tokio::test] async fn hidden() {}
pub fn after() { let password = input(); }
#[cfg(not(test))] pub fn retained() {}
"#;
        let evidence = filter(source, "rust", true);
        assert!(evidence.masked_tests);
        assert!(!evidence.text.contains("hidden"));
        assert!(evidence.text.contains("original"));
        assert!(evidence.text.lines().nth(5).unwrap().contains("after"));
        assert!(evidence.text.contains("retained"));
        assert!(filter(source, "rust", false).text.contains("hidden"));
    }

    #[test]
    fn blind_metadata_reads_withhold_test_commands_without_losing_later_product_targets() {
        let manifest =
            "[[test]]\nname = 'hidden'\n[dev-dependencies]\nhidden = '1'\n[[bin]]\nname = 'ship'";
        let blind = filter(manifest, "toml", true);
        assert!(!blind.text.contains("hidden"));
        assert_eq!(blind.text.lines().nth(5).unwrap(), "name = 'ship'");
        let scripts = r#"{
  "scripts": {
    "test:smoke": "hidden",
    "build": "compile"
  }
}"#;
        let blind = filter(scripts, "json", true);
        assert!(!blind.text.contains("hidden"));
        assert!(blind.text.contains("compile"));
        assert!(filter(scripts, "json", false).text.contains("hidden"));
    }

    #[test]
    fn malformed_rust_candidates_and_other_embedded_tests_are_withheld() {
        for (lang, text) in [
            ("rust", "#[test] fn hidden() {"),
            (
                "javascript",
                "import { test } from 'vitest';\nconst hidden = true;",
            ),
            ("python", "class TestFoo:\n    def test_hidden(self): pass"),
            ("typescript", "describe('hidden', function() {});"),
            ("java", "@Test\npublic void hidden() {}"),
            ("text", "## Testing\npytest hidden"),
        ] {
            let evidence = filter(text, lang, true);
            assert!(
                evidence.masked_tests && !evidence.text.contains("hidden"),
                "{lang}"
            );
        }
    }
}
