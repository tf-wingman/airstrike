//! Compare normalized evidence without consulting a worker or provider.
use airstrike_model::{Comparison, Field, Labels, Matcher, Observation};
use regex::Regex;
use std::borrow::Cow;
use std::collections::VecDeque;

/// Reuse costly matchers across a run's repeated scenarios. Limit the
/// working set and drop it when this evaluation finishes.
#[derive(Default)]
pub(super) struct Patterns(VecDeque<Regex>);

impl Patterns {
    fn is_match(&mut self, pattern: &str, actual: &str) -> Result<bool, String> {
        if let Some(regex) = self.0.iter().find(|regex| regex.as_str() == pattern) {
            return Ok(regex.is_match(actual));
        }
        let regex = crate::validation::pattern(pattern)?;
        let passed = regex.is_match(actual);
        if self.0.len() == 8 {
            self.0.pop_front();
        }
        self.0.push_back(regex);
        Ok(passed)
    }
}

pub(super) fn resolve<'a>(
    matcher: &'a Matcher,
    config: &Labels,
) -> Result<Cow<'a, Matcher>, String> {
    if matcher.comparison == Comparison::Matches
        || matcher.field == Field::Grade
        || !matcher.value.contains("{{")
    {
        return Ok(Cow::Borrowed(matcher));
    }
    let mut resolved = matcher.clone();
    resolved.value = crate::planner::expand_text(&matcher.value, config)?;
    Ok(Cow::Owned(resolved))
}

fn field<'a>(matcher: &Matcher, obs: &'a Observation) -> Option<Cow<'a, str>> {
    Some(match matcher.field {
        Field::ExitCode => obs.exit_code?.to_string().into(),
        Field::HttpStatus => obs.http_status?.to_string().into(),
        Field::Stdout | Field::Body => Cow::Borrowed(&obs.stdout),
        Field::Stderr => Cow::Borrowed(&obs.stderr),
        Field::DurationMs => obs.duration_ms.to_string().into(),
        Field::Status => obs.state.to_string().into(),
        Field::Json => {
            let value = obs.data.pointer(&matcher.pointer)?;
            if let Some(text) = value.as_str() {
                Cow::Borrowed(text)
            } else {
                let mut canonical = value.clone();
                canonical.sort_all_objects();
                canonical.to_string().into()
            }
        }
        Field::Grade => return None,
    })
}

fn less_or_equal(a: &str, b: &str) -> Result<bool, String> {
    let (a, b) = (a.trim(), b.trim());
    if let (Ok(a), Ok(b)) = (a.parse::<i128>(), b.parse::<i128>()) {
        return Ok(a <= b);
    }
    let number = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or("Cannot compare values as finite numbers")
    };
    Ok(number(a)? <= number(b)?)
}

pub(super) fn matches<'a>(
    matcher: &Matcher,
    obs: &'a Observation,
    patterns: &mut Patterns,
) -> Result<(bool, Cow<'a, str>), String> {
    let Some(actual) = field(matcher, obs) else {
        return match matcher.comparison {
            Comparison::Exists => Ok((false, "(absent)".into())),
            _ => Err("Missing comparison evidence".into()),
        };
    };
    let expected = matcher.value.as_str();
    let passed = match matcher.comparison {
        Comparison::Equals | Comparison::NotEquals => {
            let equal = match matcher.field {
                Field::ExitCode | Field::HttpStatus | Field::DurationMs => {
                    let value = expected
                        .parse::<i128>()
                        .map_err(|_| "Invalid numeric expectation")?;
                    actual
                        .parse::<i128>()
                        .map_err(|_| "Invalid numeric observation")?
                        == value
                }
                _ => actual == expected,
            };
            equal == (matcher.comparison == Comparison::Equals)
        }
        Comparison::Contains => actual.contains(expected),
        Comparison::NotContains => !actual.contains(expected),
        Comparison::Matches => patterns.is_match(expected, &actual)?,
        Comparison::LessOrEqual => less_or_equal(&actual, expected)?,
        Comparison::GreaterOrEqual => less_or_equal(expected, &actual)?,
        Comparison::Exists => true,
    };
    Ok((passed, actual))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn distinguish_integer_fields_from_text_that_looks_numeric() {
        let mut patterns = Patterns::default();
        let obs = Observation {
            exit_code: Some(1),
            stdout: "1".into(),
            ..Default::default()
        };
        let mut check = Matcher {
            value: "001".into(),
            ..Default::default()
        };
        assert!(matches(&check, &obs, &mut patterns).unwrap().0);
        check.field = Field::Stdout;
        assert!(!matches(&check, &obs, &mut patterns).unwrap().0);
        check.comparison = Comparison::NotEquals;
        assert!(matches(&check, &obs, &mut patterns).unwrap().0);
    }

    #[test]
    fn compiled_patterns_have_a_bounded_lifetime_and_count() {
        let mut patterns = Patterns::default();
        assert!(patterns.is_match("^yes$", "yes").unwrap());
        assert!(!patterns.is_match("^yes$", "no").unwrap());
        assert_eq!(patterns.0.len(), 1);
        for number in 0..9 {
            assert!(!patterns.is_match(&number.to_string(), "yes").unwrap());
        }
        assert_eq!(patterns.0.len(), 8);
        assert!(Patterns::default().0.is_empty());
    }

    #[test]
    fn render_values_from_frozen_dimensions_without_writing_patterns() {
        let config = Labels::from([("cost".into(), "25".into())]);
        let mut check = Matcher {
            value: "{{cost}}".into(),
            ..Default::default()
        };
        assert_eq!(resolve(&check, &config).unwrap().value, "25");
        assert!(resolve(&check, &Labels::new()).is_err());
        check.comparison = Comparison::Matches;
        assert_eq!(resolve(&check, &config).unwrap().value, "{{cost}}");
    }

    #[test]
    fn a_missing_value_never_satisfies_a_negative_comparison() {
        let obs = Observation {
            data: json!({"a/b": [null, "decoded"]}),
            ..Default::default()
        };
        let mut check = Matcher {
            field: Field::Json,
            pointer: "/a~1b/1".into(),
            value: "decoded".into(),
            ..Default::default()
        };
        let mut patterns = Patterns::default();
        assert!(matches(&check, &obs, &mut patterns).unwrap().0);
        check.comparison = Comparison::Exists;
        check.pointer = "/a~1b/0".into();
        assert!(matches(&check, &obs, &mut patterns).unwrap().0);
        check.pointer = "/missing".into();
        assert!(!matches(&check, &obs, &mut patterns).unwrap().0);
        check.comparison = Comparison::NotEquals;
        assert!(matches(&check, &obs, &mut patterns).is_err());
    }

    #[test]
    fn numeric_limits_are_inclusive_and_integer_comparisons_keep_precision() {
        assert!(less_or_equal("2.125", " 2.125\n").unwrap());
        assert!(!less_or_equal("9007199254740993", "9007199254740992").unwrap());
        for input in ["NaN", "infinity", "no data"] {
            assert!(less_or_equal(input, "1").is_err());
        }
    }
}
