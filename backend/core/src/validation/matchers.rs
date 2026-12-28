use std::collections::BTreeSet;

use airstrike_model::{Comparison, Field, Labels, Matcher};

use crate::planner::expand_text;

use super::pattern;

/// Check operand syntax with a concrete configuration. Judge roles and
/// rubrics are validated separately against the Target's agent directory.
pub fn validate_matcher(m: &Matcher, config: &Labels) -> Result<(), String> {
    check(m, config, &mut BTreeSet::new())
}

/// A common pattern can appear on thousands of promises. Remember which
/// compiled successfully during this validation only, without retaining them.
pub(super) fn check<'a>(
    m: &'a Matcher,
    config: &Labels,
    patterns: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if !m.pointer.is_empty() && (m.field != Field::Json || !valid_pointer(&m.pointer)) {
        return Err("Invalid JSON pointer".into());
    }
    if m.field == Field::Grade {
        return Ok(());
    }
    if !m.judge.is_empty() || !m.rubric.is_empty() {
        return Err("Only a grade can specify a judge and rubric".into());
    }
    if m.comparison == Comparison::Matches {
        if m.value.is_empty() {
            return Err("Empty regular expression".into());
        }
        if !patterns.contains(m.value.as_str()) {
            pattern(&m.value)?;
            patterns.insert(&m.value);
        }
        return Ok(());
    }
    let value = expand_text(&m.value, config)?;
    let valid = match m.comparison {
        Comparison::GreaterOrEqual | Comparison::LessOrEqual => {
            value.trim().parse::<f64>().is_ok_and(f64::is_finite)
        }
        Comparison::Contains | Comparison::NotContains => !value.is_empty(),
        Comparison::Equals | Comparison::NotEquals => match m.field {
            Field::ExitCode => value.parse::<i32>().is_ok(),
            Field::HttpStatus => value.parse::<u16>().is_ok(),
            Field::DurationMs => value.parse::<u64>().is_ok(),
            _ => true,
        },
        _ => true,
    };
    if !valid {
        return Err(format!(
            "Invalid expected value for {} {}",
            m.field, m.comparison
        ));
    }
    Ok(())
}

fn valid_pointer(pointer: &str) -> bool {
    // JSON Pointer tokens can be empty. Literal '~' and '/' inside a token
    // must be represented by '~0' and '~1' respectively.
    pointer.starts_with('/')
        && pointer
            .split('~')
            .skip(1)
            .all(|tail| tail.starts_with(['0', '1']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_only_valid_patterns_and_still_check_other_fields() {
        let mut patterns = BTreeSet::new();
        let m = Matcher {
            comparison: Comparison::Matches,
            value: "[a-z]+".into(),
            ..Default::default()
        };
        let invalid = Matcher {
            value: "[".into(),
            ..m.clone()
        };
        let wrong_field = Matcher {
            pointer: "/state".into(),
            ..m.clone()
        };
        let labels = Labels::new();
        check(&m, &labels, &mut patterns).unwrap();
        check(&m, &labels, &mut patterns).unwrap();
        assert!(check(&wrong_field, &labels, &mut patterns).is_err());
        assert!(check(&invalid, &labels, &mut patterns).is_err());
        assert_eq!(patterns, BTreeSet::from(["[a-z]+"]));
    }

    #[test]
    fn json_pointers_use_rfc_6901_escapes() {
        let mut m = Matcher {
            field: Field::Json,
            comparison: Comparison::Exists,
            ..Default::default()
        };
        for value in ["", "/", "/a~1b/0", "/~0/~1", "/x//"] {
            m.pointer = value.into();
            validate_matcher(&m, &Labels::new()).unwrap();
        }
        for value in ["user", "#/id", "/~2", "/~", "/~~1"] {
            m.pointer = value.into();
            assert!(validate_matcher(&m, &Labels::new()).is_err());
        }
    }

    #[test]
    fn check_operands_against_replay_semantics() {
        let mut m = Matcher::default();
        let sample = Labels::from([("exit".into(), "1".into())]);
        assert!(validate_matcher(&m, &sample).is_err());
        m.value = "{{exit}}".into();
        validate_matcher(&m, &sample).unwrap();
        assert!(validate_matcher(&m, &Labels::new()).is_err());
        m.comparison = Comparison::LessOrEqual;
        m.value = "Infinity".into();
        assert!(validate_matcher(&m, &sample).is_err());
        m.comparison = Comparison::Matches;
        m.value = "[".into();
        assert!(validate_matcher(&m, &sample).is_err());
        m.value = "^4[0-9]{2}$".into();
        validate_matcher(&m, &sample).unwrap();
        m.field = Field::Stderr;
        m.comparison = Comparison::Equals;
        m.value.clear();
        validate_matcher(&m, &sample).unwrap();
        m.comparison = Comparison::Contains;
        assert!(validate_matcher(&m, &sample).is_err());
    }
}
