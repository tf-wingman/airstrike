use super::decode;
use crate::validation::valid_key;
use airstrike_model::{Definition, Observation, ObservationState, ProgramKind, Step, strict_json};
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    #[default]
    Preserve,
    Json,
    JsonLines,
    KeyValue,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    #[default]
    Stdout,
    Stderr,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Parser {
    format: Format,
    source: Source,
}

/// Keep room for the enclosing attempt, job and run when deserializing an
/// observation. Reject null characters in both JSON keys and string values.
pub fn valid_data(value: &Value) -> bool {
    fn valid(value: &Value, depth: usize) -> bool {
        if depth > 64 {
            return false;
        }
        match value {
            Value::String(s) => !s.contains('\0'),
            Value::Object(dict) => dict
                .iter()
                .all(|(key, v)| !key.contains('\0') && valid(v, depth + 1)),
            Value::Array(items) => items.iter().all(|v| valid(v, depth + 1)),
            _ => true,
        }
    }
    valid(value, 0)
}

fn resolve(def: &Definition, step: &Step) -> Result<Parser, String> {
    if matches!(step.parser.as_str(), "" | "result_parser") {
        return Ok(Parser::default());
    }
    let mut matches = def.programs.iter().filter(|p| p.key == step.parser);
    let Some(program) = matches.next() else {
        return Err("Step parser is missing".into());
    };
    if !program.active || program.kind != ProgramKind::Parser || matches.next().is_some() {
        return Err("Step requires exactly one active parser with this key".into());
    }
    decode(program)
}

/// An explicit JSON null can be distinguished from missing data only by
/// checking the stream selected by this step's frozen parser.
pub fn json_present(def: &Definition, step: &Step, obs: &Observation) -> bool {
    if !obs.data.is_null() {
        return true;
    }
    let Ok(parser) = resolve(def, step) else {
        return false;
    };
    let input = match (parser.format, parser.source) {
        (Format::Preserve, _) | (Format::Json, Source::Stdout) => &obs.stdout,
        (Format::Json, Source::Stderr) => &obs.stderr,
        (Format::KeyValue | Format::JsonLines, _) => return false,
    };
    input.trim_matches([' ', '\n', '\r', '\t']) == "null"
}

/// Parse a step's selected stream without changing the worker's receipts.
/// Publish a derived value only if the entire input validates.
pub fn parse(def: &Definition, step: &Step, obs: &mut Observation) -> Result<(), String> {
    if step.key != obs.step {
        return Err("Parser received evidence for a different step".into());
    }
    if !valid_data(&obs.data) {
        return Err("Worker data is too deeply nested or contains a null character".into());
    }
    if obs.state != ObservationState::Completed {
        return Ok(());
    }
    let parser = resolve(def, step)?;
    let read = match parser.format {
        Format::Preserve => return Ok(()),
        Format::Json => read_json,
        Format::JsonLines => json_lines,
        Format::KeyValue => key_value,
    };
    let input = match parser.source {
        Source::Stdout => &obs.stdout,
        Source::Stderr => &obs.stderr,
    };
    if input.len() > 64 * 1024 || input.contains('\0') {
        return Err("Parser input exceeds 64 KiB or contains a null character".into());
    }
    let data = read(input)?;
    if !valid_data(&data) {
        return Err("Parsed data is too deeply nested or contains a null character".into());
    }
    obs.data = data;
    Ok(())
}

fn read_json(input: &str) -> Result<Value, String> {
    // Payloads can contain credentials. Never forward a parser excerpt.
    strict_json(input).map_err(|e| {
        format!(
            "Invalid or ambiguous JSON at line {}, column {}",
            e.line(),
            e.column()
        )
    })
}

fn json_lines(input: &str) -> Result<Value, String> {
    let mut records = Vec::new();
    for (i, line) in input.lines().enumerate() {
        let value =
            strict_json(line).map_err(|_| format!("Invalid JSON record on line {}", i + 1))?;
        records.push(value);
    }
    if records.is_empty() {
        return Err("Expected at least one JSON line".into());
    }
    Ok(Value::Array(records))
}

fn key_value(input: &str) -> Result<Value, String> {
    let mut values = serde_json::Map::new();
    for (i, line) in input.lines().enumerate() {
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("Expected key=value on line {}", i + 1));
        };
        if !valid_key(key) || values.contains_key(key) {
            return Err(format!("Invalid or repeated key on line {}", i + 1));
        }
        values.insert(key.into(), Value::String(value.into()));
    }
    if values.is_empty() {
        return Err("Expected at least one key=value line".into());
    }
    Ok(Value::Object(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Program;
    use serde_json::json;

    fn parsed(config: &str, stdout: &str, stderr: &str) -> Result<Observation, String> {
        let step = Step {
            key: "read".into(),
            parser: "custom".into(),
            ..Default::default()
        };
        let def = Definition {
            programs: vec![Program {
                key: step.parser.clone(),
                active: true,
                kind: ProgramKind::Parser,
                content: config.into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut obs = Observation {
            step: step.key.clone(),
            data: json!("original"),
            stdout: stdout.into(),
            stderr: stderr.into(),
            ..Default::default()
        };
        let result = parse(&def, &step, &mut obs);
        assert_eq!(obs.stdout, stdout);
        assert_eq!(obs.stderr, stderr);
        if result.is_err() {
            assert_eq!(obs.data, json!("original"));
        }
        result.map(|_| obs)
    }

    #[test]
    fn documented_parser_clone_accepts_the_example_receipt() {
        let guide = include_str!("../../../../defaults/README.md");
        let fence = "```";
        let sample = guide
            .split("```json")
            .nth(1)
            .unwrap()
            .split(fence)
            .next()
            .unwrap();
        let def = Definition {
            programs: vec![serde_json::from_str(sample).unwrap()],
            ..Default::default()
        };
        crate::programs::validate_programs(&def).unwrap();
        let step = Step {
            parser: "output-fields".into(),
            ..Default::default()
        };
        let mut obs = Observation {
            stdout: "result=ready".into(),
            ..Default::default()
        };
        parse(&def, &step, &mut obs).unwrap();
        assert_eq!(obs.data.pointer("/result").unwrap(), "ready");
    }

    #[test]
    fn null_is_evidence_only_on_the_selected_stream() {
        let def = Definition {
            programs: vec![Program {
                key: "err".into(),
                kind: ProgramKind::Parser,
                active: true,
                content: r#"{"format":"json","source":"stderr"}"#.into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut obs = Observation {
            stderr: "null\n".into(),
            ..Default::default()
        };
        let mut step = Step::default();
        assert!(!json_present(&def, &step, &obs));
        step.parser = "err".into();
        assert!(json_present(&def, &step, &obs));
        obs.stderr.clear();
        obs.stdout = "null".into();
        assert!(!json_present(&def, &step, &obs));
        step.parser = "result_parser".into();
        assert!(json_present(&def, &step, &obs));
        obs.stdout = "null\u{a0}".into();
        assert!(!json_present(&def, &step, &obs));
    }

    #[test]
    fn nested_json_leaves_room_for_the_run_envelope() {
        let mut data = json!(null);
        for _ in 0..64 {
            data = Value::Array(vec![data]);
        }
        assert!(valid_data(&data));
        let too_deep = Value::Array(vec![data]);
        assert!(parsed(r#"{"format":"json"}"#, &too_deep.to_string(), "").is_err());
        assert!(!valid_data(&json!([{"key": "a\0b"}])));
        assert!(!valid_data(&json!({"a\0b": 2})));
    }

    #[test]
    fn json_lines_publish_only_complete_record_sets() {
        let config = r#"{"format":"json_lines"}"#;
        let obs = parsed(config, "1\r\n[true]\r\n", "").unwrap();
        assert_eq!(obs.data, json!([1, [true]]));
        for input in ["", "[true]\n\n", "1\n{", "[]\n{\"x\":1,\"x\":2}"] {
            assert!(parsed(config, input, "").is_err());
        }
    }

    #[test]
    fn key_value_keeps_exact_values_and_rejects_invalid_keys() {
        let config = r#"{"format":"key_value"}"#;
        let obs = parsed(config, "first= a=b \r\nnext=\r\n", "").unwrap();
        assert_eq!(obs.data, json!({"first": " a=b ", "next": ""}));
        for input in ["", "x", "x=1\nx=2", " bad=value", "=empty"] {
            assert!(parsed(config, input, "").is_err());
        }
    }

    #[test]
    fn parse_json_from_the_requested_stream_only() {
        let value = json!({"a":[null, true, -1, 1, 2.5, "x", {"key": 1}]});
        let obs = parsed(
            r#"{"format":"json","source":"stderr"}"#,
            "text",
            &value.to_string(),
        )
        .unwrap();
        assert_eq!(obs.data, value);
        assert_eq!(parsed("{}", "text", "text").unwrap().data, "original");
    }

    #[test]
    fn malformed_truncated_or_contradictory_payloads_never_replace_evidence() {
        for input in [
            "",
            "[] extra",
            r#"{"private":true"#,
            r#"{"a":{"b":1,"b":0}}"#,
            r#"{"\u0000":1}"#,
            r#"{"s":"x\u0000y"}"#,
            &"a".repeat(65537),
        ] {
            let message = parsed(r#"{"format":"json"}"#, input, "").unwrap_err();
            assert!(!message.contains("private"));
        }
    }
}
