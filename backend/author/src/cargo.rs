use std::{collections::BTreeMap, fmt::Write, path::Path};

use airstrike_discovery::{Inventory, excerpt};
use airstrike_harness::Output;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    proposal::{Dependency, Proposal},
    render::digest,
};

/// Resolve path dependencies from the authorized source without running Cargo
/// or a product build script during authoring. A dependency names a package,
/// which must have an available library target.
pub fn verify(root: Option<&Path>, index: &Inventory, deps: &[Dependency]) -> Result<()> {
    for dep in deps {
        let root = root.context("A Cargo dependency requires an authorized product checkout.")?;
        let dir = Path::new(if dep.path == "." { "" } else { &dep.path });
        let manifest = dir.join("Cargo.toml");
        let file = index
            .files
            .iter()
            .find(|f| Path::new(&f.path) == manifest)
            .with_context(|| format!("No authorized Cargo.toml at {}.", dep.path))?;
        let text = excerpt(root, index, &file.path, 1, file.lines)?;
        let table = toml::from_str::<toml::Table>(&text)
            .with_context(|| format!("Cannot read the indexed manifest at {}.", file.path))?;
        let package = table
            .get("package")
            .and_then(toml::Value::as_table)
            .with_context(|| {
                format!(
                    "{} has no package. Use the library member directory.",
                    file.path
                )
            })?;
        let name = package
            .get("name")
            .and_then(toml::Value::as_str)
            .context("Missing Cargo package name.")?;
        ensure!(
            name == dep.name,
            "Use the Cargo package name {name} at {}. Only use the library name in Rust imports.",
            dep.path
        );
        let library = table.get("lib");
        let entry = library
            .and_then(|lib| lib.get("path"))
            .and_then(toml::Value::as_str)
            .unwrap_or("src/lib.rs");
        let library_path = dir.join(entry);
        ensure!(
            (library.is_some()
                || package.get("autolib").and_then(toml::Value::as_bool) != Some(false))
                && index
                    .files
                    .iter()
                    .any(|f| Path::new(&f.path) == library_path),
            "No authorized library target for {name} in {}. Use a real library or an executable interface.",
            file.path
        );
    }
    Ok(())
}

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
    }
    // A product's transitive dependencies are not visible to its test crate.
    // Only the documented JSON helper may come from the offline registry.
    let json = proposal
        .code
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| word == "serde_json")
        && !proposal
            .crates
            .iter()
            .any(|dep| matches!(dep.name.as_str(), "serde_json" | "serde-json"));
    if !proposal.crates.is_empty() || json {
        manifest.push_str("\n[dependencies]\n");
        for dep in &proposal.crates {
            writeln!(
                manifest,
                "{} = {{ path = \"/source/{}\" }}",
                dep.name, dep.path
            )?;
        }
        if json {
            manifest.push_str("serde_json = \"1\"\n");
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
    fn a_root_package_can_provide_the_default_library() -> Result<()> {
        use airstrike_discovery::{Options, scan};
        use std::fs;
        let root = tempfile::tempdir()?;
        let dir = root.path();
        fs::create_dir(dir.join("src"))?;
        fs::write(dir.join("src/lib.rs"), "pub fn read() {}")?;
        fs::write(dir.join("Cargo.toml"), "[package]\nname = 'reader'")?;
        let deps = [Dependency {
            name: "reader".into(),
            path: ".".into(),
        }];
        verify(Some(dir), &scan(dir, &Options::default())?, &deps)?;
        let options = Options {
            exclude: vec!["src/lib.rs".into()],
            ..Default::default()
        };
        assert!(verify(Some(dir), &scan(dir, &options)?, &deps).is_err());
        Ok(())
    }

    #[test]
    fn reject_a_workspace_binary_or_import_alias_before_binding() -> Result<()> {
        use airstrike_discovery::{Options, scan};
        use std::fs;
        let root = tempfile::tempdir()?;
        let dir = root.path();
        fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = ['core','app']",
        )?;
        fs::create_dir(dir.join("core"))?;
        fs::create_dir_all(dir.join("app/src"))?;
        fs::write(
            dir.join("core/Cargo.toml"),
            "[package]\nname='save-core'\n[lib]\nname='api'\npath='entry.rs'",
        )?;
        fs::write(dir.join("core/entry.rs"), "pub fn save() {}")?;
        fs::write(dir.join("app/Cargo.toml"), "[package]\nname='save'")?;
        fs::write(dir.join("app/src/main.rs"), "fn main() {}")?;
        let index = scan(dir, &Options::default())?;
        let check = |name: &str, path: &str| {
            verify(
                Some(dir),
                &index,
                &[Dependency {
                    name: name.into(),
                    path: path.into(),
                }],
            )
        };
        check("save-core", "core")?;
        for (name, path) in [
            ("api", "core"),
            ("save", "app"),
            ("save-core", "."),
            ("save-core", "other"),
        ] {
            assert!(check(name, path).is_err());
        }
        Ok(())
    }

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
        assert!(!manifest.contains("serde_json"));
    }

    #[test]
    fn json_calls_have_a_direct_dependency_without_shadowing_a_local_library() {
        let mut input = crate::proposal::tests::proposal();
        input["runner"] = serde_json::json!("cargo");
        input["code"] = serde_json::json!("use serde_json::Value; fn exercise(_: &Probe) {}");
        for name in ["viewer", "serde_json", "serde-json"] {
            input["crates"] = serde_json::json!([{"name":name,"path":"core"}]);
            let p = serde_json::from_value(input.clone()).unwrap();
            let mut out = Output::default();
            render(&mut out, "tests/read", "read", &p, &BTreeMap::new()).unwrap();
            let text = &out.files["tests/read/Cargo.toml"];
            let manifest = text.parse::<toml::Table>().unwrap();
            let deps = &manifest["dependencies"];
            assert_eq!(deps[name]["path"].as_str(), Some("/source/core"));
            assert_eq!(
                deps.get("serde_json").and_then(toml::Value::as_str),
                (name == "viewer").then_some("1")
            );
        }
    }
}
