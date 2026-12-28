use super::decode;
use airstrike_model::{Definition, Observation, ObservationState, ProgramKind, Step};
use serde::Deserialize;
mod json;

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    #[default]
    Preserve,
    Json,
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

/// Parse a step's selected stream without changing the worker's receipts.
/// Publish a derived value only if the entire input validates.
pub fn parse(def: &Definition, step: &Step, obs: &mut Observation) -> Result<(), String> {
    if step.key != obs.step {
        return Err("Parser received evidence for a different step".into());
    }
    if obs.state != ObservationState::Completed
        || matches!(step.parser.as_str(), "" | "result_parser")
    {
        return Ok(());
    }
    let mut matches = def.programs.iter().filter(|p| p.key == step.parser);
    let Some(program) = matches.next() else {
        return Err("Step parser is missing".into());
    };
    if !program.active || program.kind != ProgramKind::Parser || matches.next().is_some() {
        return Err("Step requires exactly one active parser with this key".into());
    }
    let parser = decode::<Parser>(program)?;
    let input = match parser.source {
        Source::Stdout => &obs.stdout,
        Source::Stderr => &obs.stderr,
    };
    if input.len() > 64 * 1024 || input.contains('\0') {
        return Err("Parser input exceeds 64 KiB or contains a null character".into());
    }
    obs.data = match parser.format {
        Format::Preserve => return Ok(()),
        Format::Json => json::read(input)?,
    };
    Ok(())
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
