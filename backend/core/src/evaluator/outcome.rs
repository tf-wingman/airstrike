use super::{compare, grade};
use airstrike_model::*;

// Repeated comparisons must not copy entire logs into every matrix cell.
// The full evidence remains on the attempt.
pub(super) fn excerpt(text: &str) -> String {
    const LIMIT: usize = 512;
    if text.len() <= LIMIT {
        return text.to_owned();
    }
    format!("{}… [truncated]", &text[..text.floor_char_boundary(LIMIT)])
}

fn label(expectation: Expectation, verdict: Verdict) -> &'static str {
    match (expectation, verdict) {
        (Expectation::Refuse, Verdict::Pass) => "Verified refusal",
        (Expectation::Refuse, Verdict::Fail) => "Expected refusal did not match",
        (_, Verdict::Pass) => "Expectation satisfied",
        (_, Verdict::Fail) => "Expectation contradicted",
        _ => "Comparison unresolved",
    }
}

pub(super) fn expected(matcher: &Matcher) -> String {
    if matcher.field == Field::Grade {
        return format!("Judge {} • {}", matcher.judge, excerpt(&matcher.rubric));
    }
    let field = format!("{}{}", matcher.field, excerpt(&matcher.pointer));
    if matcher.comparison == Comparison::Exists {
        return format!("{field} exists");
    }
    let value = if matcher.value.is_empty() {
        "\"\"".to_owned()
    } else {
        excerpt(&matcher.value)
    };
    format!("{field} {} {value}", matcher.comparison)
}

pub(super) fn observed(
    definition: &Definition,
    config: &Labels,
    step: &Step,
    behavior: &Behavior,
    obs: &Observation,
    patterns: &mut compare::Patterns,
) -> CheckResult {
    let mut result = CheckResult {
        verdict: Verdict::Error,
        ..Default::default()
    };
    let matcher = match compare::resolve(&behavior.check, config) {
        Ok(matcher) => matcher,
        Err(error) => {
            result.reason = error;
            return result;
        }
    };
    result.expected = expected(&matcher);
    if obs.state != ObservationState::Completed {
        if obs.state == ObservationState::Blocked {
            result.verdict = Verdict::Blocked;
        }
        result.reason = if obs.message.is_empty() {
            format!("Observation {}", obs.state)
        } else {
            excerpt(&obs.message)
        };
        return result;
    }

    if matcher.field == Field::Json && !crate::programs::json_present(definition, step, obs) {
        if matcher.comparison == Comparison::Exists {
            result.verdict = Verdict::Fail;
        }
        result.reason = "Missing JSON evidence".into();
    } else if matcher.field == Field::Grade {
        match grade::recorded(definition, behavior, obs) {
            Ok(grade) => {
                result.verdict = grade.verdict;
                result.actual = grade.verdict.to_string();
                result.provisional = grade.provisional;
                result.reason = format!(
                    "{}. {}",
                    label(behavior.expectation, grade.verdict),
                    excerpt(&grade.reason)
                );
            }
            Err(reason) => result.reason = reason.into(),
        }
    } else {
        match compare::matches(&matcher, obs, patterns) {
            Ok((passed, actual)) => {
                result.verdict = if passed { Verdict::Pass } else { Verdict::Fail };
                result.actual = excerpt(&actual);
                result.reason = label(behavior.expectation, result.verdict).into();
            }
            Err(reason) => result.reason = reason,
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(behavior: &Behavior, obs: &Observation) -> CheckResult {
        observed(
            &Definition::default(),
            &Labels::default(),
            &Step::default(),
            behavior,
            obs,
            &mut compare::Patterns::default(),
        )
    }

    #[test]
    fn an_absent_json_document_cannot_satisfy_a_null_or_presence_check() {
        let mut behavior = Behavior {
            check: Matcher {
                field: Field::Json,
                value: "null".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut obs = Observation::default();
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Error);
        behavior.check.comparison = Comparison::Exists;
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Fail);
        obs.stdout = "null\n".into();
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Pass);
        behavior.check.comparison = Comparison::Equals;
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Pass);
    }

    #[test]
    fn an_error_cannot_count_as_a_refusal() {
        let behavior = Behavior {
            expectation: Expectation::Refuse,
            check: Matcher {
                field: Field::HttpStatus,
                value: "403".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut obs = Observation {
            http_status: Some(403),
            ..Default::default()
        };
        let pass = check(&behavior, &obs);
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.reason, "Verified refusal");
        obs.http_status = Some(200);
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Fail);
        obs.http_status = None;
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Error);
        obs.state = ObservationState::Aborted;
        obs.message = "Interrupted by operator".into();
        let interrupted = check(&behavior, &obs);
        assert_eq!(interrupted.verdict, Verdict::Error);
        assert_eq!(interrupted.reason, obs.message);
        obs.state = ObservationState::Blocked;
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Blocked);
    }

    #[test]
    fn compare_all_bytes_before_limiting_the_display_excerpt() {
        let mut behavior = Behavior::default();
        behavior.check.field = Field::Body;
        behavior.check.value = "đậu".repeat(200);
        let mut obs = Observation {
            stdout: behavior.check.value.clone(),
            ..Default::default()
        };
        assert_eq!(check(&behavior, &obs).verdict, Verdict::Pass);
        obs.stdout.push('!');
        let result = check(&behavior, &obs);
        assert_eq!(result.verdict, Verdict::Fail);
        assert!(result.actual.ends_with("[truncated]"));
    }
}
