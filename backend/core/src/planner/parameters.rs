use airstrike_model::Labels;

const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Substitute each `{{dimension}}` once. A backslash before the opening
/// braces quotes a literal placeholder. Values are never evaluated as templates.
pub fn expand_text(value: &str, config: &Labels) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = value;
    while let Some((prefix, tail)) = rest.split_once("{{") {
        if let Some(prefix) = prefix.strip_suffix('\\') {
            append(&mut result, prefix)?;
            append(&mut result, "{{")?;
            rest = tail;
            continue;
        }
        let (parameter, suffix) = tail
            .split_once("}}")
            .ok_or("Unterminated dimension placeholder")?;
        let replacement = config
            .get(parameter.trim())
            .ok_or("Unknown dimension placeholder")?;
        append(&mut result, prefix)?;
        append(&mut result, replacement)?;
        rest = suffix;
    }
    append(&mut result, rest)?;
    Ok(result)
}

fn append(output: &mut String, fragment: &str) -> Result<(), String> {
    if fragment.len() > MAX_TEXT_BYTES - output.len() {
        return Err("Expanded text exceeds 64 KiB".into());
    }
    output.push_str(fragment);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutions_are_literal_and_never_recursive() {
        let config = Labels::from([
            ("greeting".into(), "Xin chào".into()),
            ("name".into(), "{{greeting}}".into()),
        ]);
        assert_eq!(
            expand_text(r"{{ greeting }} {{name}} \{{name}}", &config).unwrap(),
            "Xin chào {{greeting}} {{name}}"
        );
        assert_eq!(
            expand_text(r#"{"nested":{}}"#, &config).unwrap(),
            r#"{"nested":{}}"#
        );
    }

    #[test]
    fn reject_unbound_malformed_or_oversized_expansions() {
        let config = Labels::from([("long".into(), "x".repeat(MAX_TEXT_BYTES))]);
        assert!(expand_text("{{missing}}", &config).is_err());
        assert!(expand_text("{{long", &config).is_err());
        assert!(expand_text("{{long}}", &config).is_ok());
        assert!(expand_text("{{long}}!", &config).is_err());
    }
}
