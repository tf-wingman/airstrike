use airstrike_model::{Comparison, Field, Labels, Matcher};

use crate::planner::expand_text;

use super::pattern;

pub(super) fn check(m: &Matcher, sample: &Labels) -> Result<(), String> {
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
        pattern(&m.value)?;
        return Ok(());
    }
    let value = expand_text(&m.value, sample)?;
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
    fn json_pointers_use_rfc_6901_escapes() {
        let mut m = Matcher {
            field: Field::Json,
            comparison: Comparison::Exists,
            ..Default::default()
        };
        for value in ["", "/", "/a~1b/0", "/~0/~1", "/x//"] {
            m.pointer = value.into();
            check(&m, &Labels::new()).unwrap();
        }
        for value in ["user", "#/id", "/~2", "/~", "/~~1"] {
            m.pointer = value.into();
            assert!(check(&m, &Labels::new()).is_err());
        }
    }

    #[test]
    fn check_operands_against_replay_semantics() {
        let mut m = Matcher::default();
        let sample = Labels::from([("exit".into(), "1".into())]);
        assert!(check(&m, &sample).is_err());
        m.value = "{{exit}}".into();
        check(&m, &sample).unwrap();
        assert!(check(&m, &Labels::new()).is_err());
        m.comparison = Comparison::LessOrEqual;
        m.value = "Infinity".into();
        assert!(check(&m, &sample).is_err());
        m.comparison = Comparison::Matches;
        m.value = "[".into();
        assert!(check(&m, &sample).is_err());
        m.value = "^4[0-9]{2}$".into();
        check(&m, &sample).unwrap();
        m.field = Field::Stderr;
        m.comparison = Comparison::Equals;
        m.value.clear();
        check(&m, &sample).unwrap();
        m.comparison = Comparison::Contains;
        assert!(check(&m, &sample).is_err());
    }
}
