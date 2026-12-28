//! Explicit, single-attempt data flow from completed step observations.
use airstrike_model::{Labels, Step, Task};
mod routes;
pub use routes::step_inputs;

/// Maximum sanitized UTF-8 stdout admitted from one earlier step.
pub const MAX_STEP_OUTPUT_BYTES: usize = 8 * 1024;
/// Aggregate bound on all earlier outputs captured for one operation.
pub const MAX_STEP_INPUT_BYTES: usize = 32 * 1024;

/// Preview dimensions while retaining deferred output markers. Runtime
/// dispatch uses `expand_step` on the original frozen step and its receipts.
pub fn expand(task: &Task, config: &Labels) -> Result<Task, String> {
    let inputs = routes::Routes::task(task)?.inputs;
    if inputs.is_empty() {
        return super::parameters::expand(task, config);
    }
    let mut bindings = config.clone();
    for source in inputs {
        let key = format!("step:{source}.stdout");
        bindings.insert(key.clone(), format!("{{{{{key}}}}}"));
    }
    super::parameters::expand(task, &bindings)
}

/// Expand dimensions and required observation bytes together, exactly once.
/// The executor must supply only verified outputs of this same attempt.
pub fn expand_step(step: &Step, config: &Labels, outputs: &Labels) -> Result<Step, String> {
    let routes = routes::Routes::step(step)?;
    if outputs.keys().ne(routes.inputs.iter()) {
        return Err("The available outputs differ from the step's declared inputs".into());
    }
    validate_outputs(outputs)?;
    let mut bindings = config.clone();
    for (key, value) in outputs {
        bindings.insert(format!("step:{key}.stdout"), value.clone());
    }
    let mut result = step.clone();
    result.task = super::parameters::expand(&step.task, &bindings)?;
    crate::validation::validate_task(&result.task)?;
    if let Task::Browser { steps, .. } = &mut result.task {
        // This marker is forbidden in submitted definitions. Only an actual
        // dynamic fill asks the browser worker to check the destination DOM.
        for i in routes.fills {
            steps[i]["data_only"] = serde_json::Value::Bool(true);
        }
        if serde_json::to_vec(&result.task)
            .map_err(|_| "Invalid browser task")?
            .len()
            > (1 << 20) - 256
        {
            return Err("Expanded task exceeds the browser request size limit".into());
        }
    }
    Ok(result)
}

/// Preserve accepted bytes exactly. Never forward incomplete or masked data as
/// if it were the requested response. Error messages contain no payload text.
pub fn validate_outputs(outputs: &Labels) -> Result<(), String> {
    let mut remaining = MAX_STEP_INPUT_BYTES;
    for value in outputs.values() {
        if value.len() > MAX_STEP_OUTPUT_BYTES {
            return Err("A step output exceeds 8 KiB".into());
        }
        remaining = remaining
            .checked_sub(value.len())
            .ok_or("Captured step outputs exceed 32 KiB")?;
        if value.trim().is_empty()
            || value.to_ascii_lowercase().contains("[redacted]")
            || value
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(
                "A required step output is empty, masked or contains control characters".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_output_bytes_and_never_expose_the_input_in_errors() {
        for bad in [" ", "hello\u{7f}", "bearer [REDACTED]", &"é".repeat(4097)] {
            let data = Labels::from([("prior".into(), bad.into())]);
            let error = validate_outputs(&data).unwrap_err();
            if !bad.trim().is_empty() {
                assert!(!error.contains(bad));
            }
        }
        let mut data: Labels = (0..4).map(|i| (i.to_string(), "x".repeat(8192))).collect();
        assert!(validate_outputs(&data).is_ok());
        data.insert("extra".into(), "x".into());
        assert!(validate_outputs(&data).is_err());
        let safe = Labels::from([("prior".into(), "one\n\ttwo\r\n".into())]);
        assert!(validate_outputs(&safe).is_ok());
    }
}

#[cfg(test)]
mod binding {
    use super::*;
    use serde_json::json;

    fn consumer(task: Task) -> Step {
        Step {
            key: "consumer".into(),
            requires: vec!["ask".into()],
            task,
            ..Default::default()
        }
    }

    #[test]
    fn observation_bytes_cannot_change_json_shape_or_trigger_reexpansion() {
        let step = consumer(Task::Http {
            url: "https://example.org".into(),
            method: "POST".into(),
            body: json!({"value":"{{role}} {{step:ask.stdout}}"}).to_string(),
        });
        let config = Labels::from([("role".into(), "viewer".into())]);
        let Task::Http { body, .. } = expand(&step.task, &config).unwrap() else {
            panic!()
        };
        assert_eq!(body, r#"{"value":"viewer {{step:ask.stdout}}"}"#);
        assert!(expand_step(&step, &config, &Labels::new()).is_err());
        let raw = r#"{{role}}","extra":"{{step:ask.stdout}}"#;
        let inputs = Labels::from([("ask".into(), raw.into())]);
        let Task::Http { body, .. } = expand_step(&step, &config, &inputs).unwrap().task else {
            panic!()
        };
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            json!({"value":format!("viewer {raw}")})
        );
    }

    #[test]
    fn templated_requests_reject_duplicate_decoded_json_keys_but_keep_static_bytes() {
        let request = |body: &str| {
            consumer(Task::Http {
                url: "https://example.org".into(),
                method: "POST".into(),
                body: body.into(),
            })
        };
        let config = Labels::from([("role".into(), "editor".into())]);
        for body in [
            r#"{"x":"{{role}}","\u0078":"other"}"#,
            r#"[{"q":"first","q":"\u007B\u007bstep:ask.stdout}}"}]"#,
        ] {
            let step = request(body);
            assert!(step_inputs(&step).is_err());
            assert!(expand(&step.task, &config).is_err());
        }
        for body in [r#"{"x":0,"x":1}"#, r#"{"x": "\u007b"}"#, "{malformed"] {
            let step = request(body);
            assert_eq!(expand_step(&step, &config, &Labels::new()).unwrap(), step);
        }
    }

    #[test]
    fn mark_only_fills_receiving_dynamic_bytes() {
        let step = consumer(Task::Browser {
            url: "https://example.org".into(),
            steps: vec![
                json!({"op":"fill","selector":"textarea","value":"{{step:ask.stdout}}"}),
                json!({"op":"fill","selector":"textarea","value":"static"}),
            ],
            screenshot: false,
        });
        let data = Labels::from([("ask".into(), "message".into())]);
        let Task::Browser { steps, .. } = expand_step(&step, &Labels::new(), &data).unwrap().task
        else {
            panic!()
        };
        assert_eq!(steps[0]["data_only"], true);
        assert!(steps[1].get("data_only").is_none());
    }

    #[test]
    fn agent_goals_bind_exactly_the_referenced_outputs_in_one_pass() {
        let step = consumer(Task::Agent {
            agent: "driver".into(),
            goal: r"{{role}} \{{step:unused.stdout}} {{ step:ask.stdout }} {{step:ask.stdout}}"
                .into(),
            rationale: "Choose a follow-up based on the actual response".into(),
        });
        let config = Labels::from([("role".into(), "{{step:ask.stdout}}".into())]);
        let mut outputs = Labels::from([("ask".into(), "{{role}}".into())]);
        let expanded = expand_step(&step, &config, &outputs).unwrap();
        let Task::Agent { goal, .. } = expanded.task else {
            panic!()
        };
        assert_eq!(
            goal,
            "{{step:ask.stdout}} {{step:unused.stdout}} {{role}} {{role}}"
        );
        outputs.insert("unused".into(), "unexpected".into());
        assert!(expand_step(&step, &config, &outputs).is_err());
        outputs.remove("ask");
        assert!(expand_step(&step, &config, &outputs).is_err());
    }

    #[test]
    fn malformed_or_recursive_references_are_not_valid_step_inputs() {
        for goal in [
            "{{step:ask.stderr}}",
            "{{step:ask.stdout",
            "{{step:.stdout}}",
            "{{step:ask stdout}}",
            "{{step:ask/other.stdout}}",
            "{{step:consumer.stdout}}",
        ] {
            let mut step = consumer(Task::Agent {
                agent: "driver".into(),
                goal: goal.into(),
                rationale: "Adapt a question".into(),
            });
            step.requires.push("consumer".into());
            assert!(step_inputs(&step).is_err(), "{goal}");
        }
    }
}
