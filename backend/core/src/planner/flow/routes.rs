use crate::validation::valid_key;
use airstrike_model::{Step, Task};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Routes {
    pub inputs: BTreeSet<String>,
    pub fills: Vec<usize>,
}

/// Resolve explicit references only. The case validator separately enforces
/// earlier occurrence order and the permitted output producer roles.
pub fn step_inputs(step: &Step) -> Result<BTreeSet<String>, String> {
    Ok(Routes::step(step)?.inputs)
}

impl Routes {
    pub(super) fn step(step: &Step) -> Result<Self, String> {
        let routes = Self::task(&step.task)?;
        for name in &routes.inputs {
            if name == &step.key || !step.requires.contains(name) {
                return Err(format!(
                    "Step '{}' must explicitly require earlier step '{name}'",
                    step.key
                ));
            }
        }
        Ok(routes)
    }

    pub(super) fn task(task: &Task) -> Result<Self, String> {
        let mut routes = Self::default();
        match task {
            Task::CommandMap { .. } => {} // Fixed command keys and literal filters only.
            Task::Echo { text, .. }
            | Task::Script { script: text }
            | Task::Command { command: text } => {
                routes.text(text, false)?;
            }
            Task::Agent {
                agent,
                goal,
                rationale,
            } => {
                routes.text(agent, false)?;
                routes.text(rationale, false)?;
                routes.text(goal, true)?;
            }
            Task::Http { url, method, body } => {
                routes.text(url, false)?;
                routes.text(method, false)?;
                if let Some(value) = crate::planner::parameters::json_template(body)? {
                    routes.json(&value, true)?;
                } else {
                    routes.text(body, false)?;
                }
            }
            Task::Browser { url, steps, .. } => {
                routes.text(url, false)?;
                for (index, operation) in steps.iter().enumerate() {
                    let fill =
                        operation["op"] == "fill" && !sensitive(&operation["selector"].to_string());
                    let fields = operation.as_object().ok_or("Invalid browser operation")?;
                    for (key, value) in fields {
                        routes.text(key, false)?;
                        if fill && key == "value" && value.is_string() {
                            if routes.text(value.as_str().unwrap_or_default(), true)? {
                                routes.fills.push(index);
                            }
                        } else {
                            routes.json(value, false)?;
                        }
                    }
                }
            }
        }
        Ok(routes)
    }

    fn json(&mut self, node: &Value, allowed: bool) -> Result<(), String> {
        match node {
            Value::String(s) => {
                self.text(s, allowed)?;
            }
            Value::Array(items) => {
                for value in items {
                    self.json(value, allowed)?;
                }
            }
            Value::Object(fields) => {
                for (key, value) in fields {
                    self.text(key, false)?;
                    self.json(value, allowed && !sensitive(key) && !control(key))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, mut rest: &str, allowed: bool) -> Result<bool, String> {
        let mut used = false;
        while let Some((prefix, tail)) = rest.split_once("{{") {
            rest = tail;
            if prefix.ends_with('\\') {
                continue;
            }
            let Some(reference) = tail.trim_start().strip_prefix("step:") else {
                continue;
            };
            let invalid = "Expected a step output reference such as {{step:ask.stdout}}";
            let (token, suffix) = reference.split_once("}}").ok_or(invalid)?;
            let key = token
                .trim_end()
                .strip_suffix(".stdout")
                .filter(|k| valid_key(k))
                .ok_or(invalid)?;
            if !allowed {
                return Err("This destination cannot receive a previous step output".into());
            }
            self.inputs.insert(key.into());
            used = true;
            rest = suffix;
        }
        Ok(used)
    }
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn sensitive(value: &str) -> bool {
    // Match the browser worker's short credential words at camel-case,
    // acronym and numeric boundaries, including "OTPCode" and "pin1".
    let mut words = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    let mut previous = ' ';
    while let Some(ch) = chars.next() {
        if previous.is_ascii_alphabetic()
            && (ch.is_ascii_digit()
                || ch.is_ascii_uppercase()
                    && (previous.is_ascii_lowercase()
                        || chars.peek().is_some_and(char::is_ascii_lowercase)))
        {
            words.push(' ');
        }
        words.push(ch.to_ascii_lowercase());
        previous = ch;
    }
    let key = normalized(value);
    let protected = [
        "pw", "pwd", "pin", "otp", "totp", "mfa", "2fa", "cvv", "cvc", "ssn", "auth", "key", "sig",
    ];
    words
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| protected.contains(&word))
        || [
            "authorization",
            "bearer",
            "cookie",
            "password",
            "passcode",
            "passkey",
            "passwd",
            "secret",
            "token",
            "signature",
            "apikey",
            "accesskey",
            "privatekey",
            "credential",
            "passphrase",
            "sessionid",
            "securitykey",
            "creditcard",
            "cardnumber",
            "ccnumber",
            "onetime",
            "pincode",
            "verificationcode",
            "recoverycode",
            "securitycode",
            "username",
            "email",
            "login",
            "signin",
            "webauthn",
        ]
        .iter()
        .any(|fragment| key.contains(fragment))
}

fn control(value: &str) -> bool {
    let key = normalized(value);
    [
        "role",
        "method",
        "model",
        "provider",
        "system",
        "developer",
        "instruction",
        "instructions",
        "origin",
        "host",
        "port",
        "domain",
        "href",
    ]
    .contains(&key.as_str())
        || [
            "url", "uri", "path", "selector", "script", "tool", "command", "header", "endpoint",
            "callback", "webhook", "function", "shell", "redirect", "filename",
        ]
        .iter()
        .any(|fragment| key.starts_with(fragment) || key.ends_with(fragment))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_explicit_prior_outputs_in_json_data_fields() {
        let mut step = Step {
            key: "submit".into(),
            requires: vec!["ask".into()],
            task: Task::Http {
                url: "https://example.org".into(),
                method: "POST".into(),
                body: json!({"messages":[{"content":"{{step:ask.stdout}}"}]}).to_string(),
            },
            ..Default::default()
        };
        assert_eq!(step_inputs(&step).unwrap(), BTreeSet::from(["ask".into()]));
        step.requires.clear();
        assert!(step_inputs(&step).is_err());
        for body in [
            "{{step:ask.stdout}}",
            r#"{"api-key":"{{step:ask.stdout}}"}"#,
            r#"{"currentMFA":"{{step:ask.stdout}}"}"#,
            r#"{"OTPCode":"{{step:ask.stdout}}"}"#,
            r#"{"pin1":{"value":"{{step:ask.stdout}}"}}"#,
            r#"{"password":{"value":"{{step:ask.stdout}}"}}"#,
            r#"{"{{step:ask.stdout}}":1}"#,
            r#"{"tools":[{"value":"{{step:ask.stdout}}"}]}"#,
            r#"{"messages":[{"role":"{{step:ask.stdout}}"}]}"#,
            r#"{"source_url":"{{step:ask.stdout}}"}"#,
        ] {
            let task = Task::Http {
                url: "https://example.org".into(),
                method: "POST".into(),
                body: body.into(),
            };
            assert!(Routes::task(&task).is_err());
        }
    }

    #[test]
    fn credential_fields_and_browser_controls_never_receive_step_bytes() {
        for operation in [
            json!({"op":"fill","selector":{"label":"PIN"},"value":"{{step:x.stdout}}"}),
            json!({"op":"fill","selector":"#enterOTPCode","value":"{{step:x.stdout}}"}),
            json!({"op":"fill","selector":"input[name=otp]","value":"{{step:x.stdout}}"}),
            json!({"op":"fill","selector":{"role":"textbox","name":"API key"},"value":"{{step:x.stdout}}"}),
            json!({"op":"click","selector":{"text":"{{step:x.stdout}}"}}),
            json!({"op":"goto","url":"https://example.org/{{step:x.stdout}}"}),
            json!({"op":"text","selector":"p","value":"{{step:x.stdout}}"}),
        ] {
            let task = Task::Browser {
                url: "https://example.org".into(),
                steps: vec![operation],
                screenshot: false,
            };
            assert!(Routes::task(&task).is_err());
        }
    }
}
