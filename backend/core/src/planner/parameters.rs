use airstrike_model::{Labels, Task};
use serde_json::Value;

const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Expand data fields only. Operators control command names, script execution,
/// browser actions and file paths independently of configuration values.
pub fn expand(task: &Task, config: &Labels) -> Result<Task, String> {
    let mut task = task.clone();
    match &mut task {
        Task::Echo { text, .. } | Task::Agent { goal: text, .. } => {
            *text = expand_text(text, config)?;
        }
        Task::Http { body, .. } => {
            if body.contains("{{") {
                *body = expand_body(body, config)?;
            }
        }
        Task::Browser { steps, .. } => {
            let mut budget = MAX_TEXT_BYTES;
            for step in steps {
                if matches!(
                    step.get("op").and_then(Value::as_str),
                    Some("fill" | "text" | "url")
                ) && let Some(Value::String(value)) = step.get_mut("value")
                {
                    expand_value(value, config, &mut budget)?;
                }
            }
        }
        Task::Command { .. } | Task::Script { .. } => {}
    }
    Ok(task)
}

fn expand_body(body: &str, config: &Labels) -> Result<String, String> {
    fn walk(value: &mut Value, config: &Labels, budget: &mut usize) -> Result<(), String> {
        match value {
            Value::String(text) => expand_value(text, config, budget)?,
            Value::Array(items) => {
                for item in items {
                    walk(item, config, budget)?;
                }
            }
            Value::Object(map) => {
                for item in map.values_mut() {
                    walk(item, config, budget)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    let mut data: Value = match serde_json::from_str(body) {
        Ok(data) => data,
        Err(_)
            if body.trim_start().starts_with(['{', '['])
                && !body.trim_start().starts_with("{{") =>
        {
            return Err("Use placeholders in quoted JSON values".into());
        }
        Err(_) => return expand_text(body, config),
    };
    let mut budget = MAX_TEXT_BYTES;
    walk(&mut data, config, &mut budget)?;
    let body = data.to_string();
    if body.len() > MAX_TEXT_BYTES {
        return Err("Expanded JSON body exceeds 64 KiB".into());
    }
    Ok(body)
}

fn expand_value(text: &mut String, config: &Labels, remaining: &mut usize) -> Result<(), String> {
    *text = expand_text(text, config)?;
    *remaining = remaining
        .checked_sub(text.len())
        .ok_or("Expanded values exceed 64 KiB")?;
    Ok(())
}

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
    fn http_substitution_preserves_json_values_and_shape() {
        let config = Labels::from([("input".into(), r#"x","extra":"value"#.into())]);
        let body = expand_body(r#"{"items":["{{input}}"]}"#, &config).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            serde_json::json!({"items":[config["input"]]})
        );
        assert!(expand_body(r#"{"items":[{{input}}]}"#, &config).is_err());
        assert_eq!(expand_body("{{input}}", &config).unwrap(), config["input"]);
    }

    #[test]
    fn dimensions_do_not_change_commands_scripts_or_browser_controls() {
        let config = Labels::from([("name".into(), "sample".into())]);
        for task in [
            Task::Command {
                command: "{{name}}".into(),
            },
            Task::Script {
                script: "echo {{name}}".into(),
            },
        ] {
            assert_eq!(expand(&task, &config).unwrap(), task);
        }
        let task = Task::Browser {
            url: "https://example.org".into(),
            steps: vec![serde_json::json!({"op":"fill","selector":"{{name}}","value":"{{name}}"})],
            screenshot: false,
        };
        let Task::Browser { steps, .. } = expand(&task, &config).unwrap() else {
            panic!()
        };
        assert_eq!(steps[0]["value"], "sample");
        assert_eq!(steps[0]["selector"], "{{name}}");
    }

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
