//! Check the structure and references of working definitions.

mod filters;
pub use filters::validate_filters;

use regex::{Regex, RegexBuilder};

/// Local keys are stable identifiers, separate from display names.
pub fn valid_key(key: &str) -> bool {
    key.len() <= 64
        && key
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Use the same compiler and complexity limits for authoring and replay.
/// Regex diagnostics can contain the complete input, so avoid echoing them.
pub fn pattern(value: &str) -> Result<Regex, String> {
    if value.len() > 8192 {
        return Err("Regular expressions may contain at most 8192 bytes".into());
    }
    RegexBuilder::new(value)
        .size_limit(1 << 20)
        .build()
        .map_err(|_| "Invalid or overly complex regular expression".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_only_bounded_ascii_identifiers() {
        for key in ["0", "Editor-save.v1_2", &"a".repeat(64)] {
            assert!(valid_key(key));
        }
        for key in [
            "",
            "_a",
            "../next",
            "a/b",
            "a\n",
            "a b",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!valid_key(key));
        }
    }

    #[test]
    fn bound_regex_compilation_without_echoing_inputs() {
        assert!(pattern("^HTTP [0-9]{3}$").unwrap().is_match("HTTP 201"));
        assert!(!pattern("(private").unwrap_err().contains("private"));
        assert!(pattern(&"a".repeat(8193)).is_err());
        assert!(pattern(r"\w{10000}").is_err());
    }
}
