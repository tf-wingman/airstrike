use std::collections::BTreeMap;

use airstrike_harness::Output;
use anyhow::{Result, ensure};
use serde_json::Value;

use crate::render::digest;

// Node loads the input file as ordinary JS Numbers. A rounded integer can
// exercise a different resource even if the expected result is a string.
fn safe_numbers(value: &Value) -> bool {
    match value {
        Value::Number(n) => n
            .as_f64()
            .is_some_and(|v| v.abs() < 9_007_199_254_740_992.0),
        Value::Object(fields) => fields.values().all(safe_numbers),
        Value::Array(items) => items.iter().all(safe_numbers),
        _ => true,
    }
}

pub fn render(
    out: &mut Output,
    folder: &str,
    code: &str,
    data: &BTreeMap<&String, Value>,
) -> Result<Vec<String>> {
    for (id, row) in data {
        ensure!(
            safe_numbers(row),
            "Variant {id} exceeds the JavaScript safe integer range. Use an exact runner or omit this row with a gap. Keep the other rows."
        );
    }
    let helper = include_str!("../templates/probe.js");
    let module = format!("probe_{}.js", digest(helper.as_bytes()));
    out.files
        .insert(format!("tests/support/{module}"), helper.into());
    out.put_json(format!("{folder}/rows.json"), data)?;
    let path = format!("{folder}/playwright.config.js");
    out.files.insert(
        path.clone(),
        include_str!("../templates/playwright.config.js").into(),
    );
    let script = format!(
        r#"{code}

const {{ test: _test }} = require('@playwright/test')
const {{ Probe: _Probe }} = require('../support/{module}')
const _rows = require('./rows.json')

for (const [variant, row] of Object.entries(_rows)) {{
  _test(variant, async ({{ page }}, info) => {{
    const probe = new _Probe('case.spec.js › ' + variant, row, info)
    try {{
      await exercise(probe, page)
    }} catch (error) {{
      await probe.failureScreenshot(page)
      throw error
    }}
  }})
}}
"#
    );
    out.files.insert(format!("{folder}/case.spec.js"), script);
    Ok(vec!["--config".into(), path])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reject_rounded_browser_inputs_before_writing_any_files() {
        let id = "row".to_owned();
        for number in [i64::MIN, -9_007_199_254_740_992, 9_007_199_254_740_993] {
            let data = BTreeMap::from([(&id, json!({"inputs":{"ids":[number]}}))]);
            let mut out = Output::default();
            let error = render(&mut out, "tests/row", "", &data).unwrap_err();
            assert!(error.to_string().contains("Variant row"));
            assert!(out.files.is_empty());
        }
        assert!(safe_numbers(&json!([
            9_007_199_254_740_991_i64,
            -0.5,
            "9007199254740993"
        ])));
    }
}
