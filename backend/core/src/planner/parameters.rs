use airstrike_model::{CommandRoute, Labels, Task};
use serde_json::Value;
use url::{Url, form_urlencoded::byte_serialize};

const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Planning, placement and dispatch must choose the same fixed binding.
/// A filter compares literal dimension values, never worker arguments.
pub(super) fn command_for<'a>(
    routes: &'a [CommandRoute],
    config: &Labels,
) -> Result<&'a str, String> {
    let mut matching = routes
        .iter()
        .filter(|route| super::obligations::matches(&route.when, config));
    let route = matching
        .next()
        .ok_or("No command route matches this configuration")?;
    if matching.next().is_some() {
        return Err("Multiple command routes match this configuration".into());
    }
    if route.when.is_empty() || !crate::validation::valid_key(&route.command) {
        return Err("Expected a fixed command and nonempty route conditions".into());
    }
    Ok(&route.command)
}

/// Interpolate data fields only. Operators control command names, script
/// execution, browser actions and file paths independently of dimension data.
pub(super) fn expand(task: &Task, config: &Labels) -> Result<Task, String> {
    if let Task::CommandMap { routes } = task {
        return Ok(Task::Command {
            command: command_for(routes, config)?.into(),
        });
    }
    let mut task = task.clone();
    match &mut task {
        Task::Echo { text, .. } | Task::Agent { goal: text, .. } => {
            *text = expand_text(text, config)?;
        }
        Task::Http { url, body, .. } => {
            expand_url(url, config)?;
            if templated(body) {
                *body = expand_body(body, config)?;
            }
        }
        Task::Browser { url, steps, .. } => {
            expand_url(url, config)?;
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
        Task::CommandMap { .. } => unreachable!("resolved before interpolation"),
    }
    Ok(task)
}

/// Encode replacements as individual data components. Keep the operator's
/// origin intact even when a dimension value contains URL delimiters.
pub(super) fn expand_url(url: &mut String, config: &Labels) -> Result<(), String> {
    if !url.contains("{{") {
        return Ok(());
    }
    let error = "URL placeholders need a fixed HTTP(S) origin";
    let (scheme, rest) = url.split_once("://").ok_or(error)?;
    let authority = rest.split(['/', '?', '#']).next().ok_or(error)?;
    if authority.is_empty() || authority.contains("{{") || authority.contains(['@', '\\']) {
        return Err(error.into());
    }
    let original = Url::parse(&format!("{scheme}://{authority}")).map_err(|_| error)?;
    if !matches!(original.scheme(), "http" | "https") {
        return Err(error.into());
    }
    let encoded = config
        .iter()
        .map(|(key, value)| {
            let value = byte_serialize(value.as_bytes())
                .collect::<String>()
                .replace('+', "%20");
            (key.clone(), value)
        })
        .collect();
    let expanded = expand_text(url, &encoded)?;
    if expanded.len() > 8192 {
        return Err("Expanded URL exceeds 8 KiB".into());
    }
    let parsed = crate::validation::endpoint(&expanded).map_err(|_| error)?;
    if parsed.origin() != original.origin() {
        return Err(error.into());
    }
    *url = expanded;
    Ok(())
}

fn templated(body: &str) -> bool {
    body.contains("{{")
        || (body.contains("\\u007")
            && body
                .replace("\\u007b", "{")
                .replace("\\u007B", "{")
                .contains("{{"))
}

/// Use the same decoded JSON for destination checks and interpolation. A
/// static request may intentionally carry malformed JSON for a refusal test.
pub(super) fn json_template(body: &str) -> Result<Option<Value>, String> {
    if !templated(body) {
        return Ok(None);
    }
    match airstrike_model::strict_json(body) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.is_data() => Err("Templated JSON requires distinct object keys".into()),
        Err(_)
            if body.trim_start().starts_with(['{', '['])
                && !body.trim_start().starts_with("{{") =>
        {
            Err("Use placeholders in quoted JSON values".into())
        }
        Err(_) => Ok(None),
    }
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

    let Some(mut data) = json_template(body)? else {
        return expand_text(body, config);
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
            .ok_or("Unterminated parameter placeholder")?;
        let replacement = config
            .get(parameter.trim())
            .ok_or("Unknown parameter placeholder")?;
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
    fn url_parameters_cannot_select_an_origin_or_add_query_keys() {
        let config = Labels::from([("input".into(), "a + b&extra=/".into())]);
        let mut url = "https://example.org/{{input}}?s={{input}}".to_owned();
        expand_url(&mut url, &config).unwrap();
        assert_eq!(
            url,
            "https://example.org/a%20%2B%20b%26extra%3D%2F?s=a%20%2B%20b%26extra%3D%2F"
        );
        for url in [
            "{{input}}://example.org",
            "https://{{input}}",
            "https:///{{input}}",
            "https://example.org:{{input}}",
            "https://{{input}}@example.org",
            "file:///{{input}}",
            "https://127.1/{{input}}",
        ] {
            assert!(expand_url(&mut url.to_owned(), &config).is_err());
        }
    }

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
        assert_eq!(
            expand_text("{{missing}}", &config).unwrap_err(),
            "Unknown parameter placeholder"
        );
        assert_eq!(
            expand_text("{{long", &config).unwrap_err(),
            "Unterminated parameter placeholder"
        );
        assert!(expand_text("{{long}}", &config).is_ok());
        assert!(expand_text("{{long}}!", &config).is_err());
    }
}
