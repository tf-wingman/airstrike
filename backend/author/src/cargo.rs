use std::{collections::BTreeMap, fmt::Write};

use airstrike_harness::Output;
use anyhow::Result;
use serde_json::Value;

use crate::{proposal::Proposal, render::digest};

/// Rust identifiers are independent of arbitrary punctuation in variant IDs.
pub fn native_id(variant: &str) -> String {
    format!("variant_{}", digest(variant.as_bytes()))
}

pub fn render(
    out: &mut Output,
    folder: &str,
    id: &str,
    proposal: &Proposal,
    data: &BTreeMap<&String, Value>,
) -> Result<Vec<String>> {
    let helper = include_str!("../templates/probe.rs");
    let module = format!("probe_{}.rs", digest(helper.as_bytes()));
    out.files
        .insert(format!("tests/support/{module}"), helper.into());
    let mut manifest = format!(
        "[package]\nname = \"{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\npath = \"lib.rs\"\n"
    );
    if !proposal.crates.is_empty() {
        manifest.push_str("\n[package.metadata.airstrike]\nuse-product-lock = true\n");
        manifest.push_str("\n[dependencies]\n");
        for dep in &proposal.crates {
            writeln!(
                manifest,
                "{} = {{ path = \"/source/{}\" }}",
                dep.name, dep.path
            )?;
        }
    }
    // Each build runs in disposable storage. Keep test assertions enabled
    // without retaining compiler caches or full debug symbols.
    manifest.push_str("\n[profile.test]\ndebug = 0\nincremental = false\n");
    let path = format!("{folder}/Cargo.toml");
    out.files.insert(path.clone(), manifest);
    let mut code = format!(
        "#[path = \"../support/{module}\"]\nmod evidence;\nuse evidence::Probe;\n\n{}\n",
        proposal.code
    );
    for (variant, row) in data {
        let test = native_id(variant);
        let inputs: Vec<_> = row["inputs"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key, value.to_string()))
            .collect();
        let checks: Vec<_> = row["checks"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, c)| {
                (
                    key,
                    c["step"].as_str().unwrap(),
                    c["expected"].to_string(),
                    c["output"].as_str(),
                )
            })
            .collect();
        writeln!(
            code,
            "\n#[test]\nfn {test}() {{\n    let probe = Probe::new({test:?}, {variant:?}, &{inputs:?}, &{checks:?});\n    exercise(&probe);\n}}"
        )?;
    }
    out.files.insert(format!("{folder}/lib.rs"), code);
    Ok(vec!["--manifest-path".into(), path, "--lib".into()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_generated_test_artifacts_without_changing_product_dependencies() {
        let mut input = crate::proposal::tests::proposal();
        input["runner"] = serde_json::json!("cargo");
        input["crates"] = serde_json::json!([{"name":"viewer","path":"crates/viewer"}]);
        let proposal = serde_json::from_value(input).unwrap();
        let mut out = Output::default();
        render(&mut out, "tests/read", "read", &proposal, &BTreeMap::new()).unwrap();
        let manifest = &out.files["tests/read/Cargo.toml"];
        assert!(manifest.contains("[package.metadata.airstrike]\nuse-product-lock = true"));
        assert!(
            manifest.contains("[dependencies]\nviewer = { path = \"/source/crates/viewer\" }\n")
        );
        assert!(manifest.contains("[profile.test]\ndebug = 0\nincremental = false\n"));
    }
}
