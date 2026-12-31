use std::collections::BTreeMap;

use airstrike_harness::Output;
use anyhow::Result;
use serde_json::Value;

use crate::render::digest;

pub fn render(
    out: &mut Output,
    folder: &str,
    code: &str,
    data: &BTreeMap<&String, Value>,
) -> Result<Vec<String>> {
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
