//! Compare normalized evidence without consulting a worker or provider.
use airstrike_model::{Comparison, Field, Labels, Matcher, Observation};
use std::borrow::Cow;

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
) -> Result<(bool, Cow<'a, str>), String> {
    let Some(actual) = field(matcher, obs) else {
        return match matcher.comparison {
            Comparison::Exists => Ok((false, "(absent)".into())),
            _ => Err("Missing comparison evidence".into()),
        };
    };
    let expected = matcher.value.as_str();
    let passed = match matcher.comparison {
        Comparison::Equals => actual == expected,
        Comparison::NotEquals => actual != expected,
        Comparison::Contains => actual.contains(expected),
        Comparison::NotContains => !actual.contains(expected),
        Comparison::Matches => crate::validation::pattern(expected)?.is_match(&actual),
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
        assert!(matches(&check, &obs).unwrap().0);
        check.comparison = Comparison::Exists;
        check.pointer = "/a~1b/0".into();
        assert!(matches(&check, &obs).unwrap().0);
        check.pointer = "/missing".into();
        assert!(!matches(&check, &obs).unwrap().0);
        check.comparison = Comparison::NotEquals;
        assert!(matches(&check, &obs).is_err());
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
