//! Generate the same identity in the native test, profile and binding. Product
//! code stays in the test repository. Never evaluate it in the agent process.
use std::collections::BTreeMap;

use airstrike_harness::Output;
use airstrike_runner::{Binding, RunProfile, Runner};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    Assignment,
    proposal::{Proposal, Row},
};

pub(crate) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))[..12].to_owned()
}

pub(super) fn profile_prefix(case: &airstrike_cases::Case) -> String {
    let slug: String = case
        .id
        .chars()
        .take(32)
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("case_{slug}_r{}_", case.revision)
}

fn family_id(job: &Assignment, rows: &[&Row]) -> Result<String> {
    // A missing script retains its original profile, including the names
    // produced before design fingerprints were part of profile IDs.
    if let Some(pin) = job
        .restore
        .get(&rows[0].variant_id)
        .filter(|pin| !pin.replace)
    {
        return Ok(pin.profile_id.clone());
    }
    let case = &job.case;
    let variants = rows.iter().map(|r| &r.variant_id).collect::<Vec<_>>();
    let suffix = digest(&serde_json::to_vec(&(
        &case.id,
        case.revision,
        variants,
        &job.design_digest,
    ))?);
    Ok(format!("{}{suffix}", profile_prefix(case)))
}

/// Only the explicitly selected claims appear in the native binding. Check
/// references use the original type, even if an input resembles a reference.
fn row_data(job: &Assignment, row: &Row, folder: &str) -> Result<Value> {
    let resolved = job
        .resolved
        .iter()
        .find(|v| v.variant.id == row.variant_id)
        .context("Missing resolved variant")?;
    let mut checks = BTreeMap::new();
    for step in &resolved.steps {
        for check in &step.checks {
            if row.check_ids.contains(&check.id) {
                let original = job.case.checks().find(|c| c.id == check.id).unwrap();
                let output = original
                    .expected
                    .as_ref()
                    .or_else(|| resolved.variant.expected.get(&check.id))
                    .and_then(|v| v["$output"].as_str());
                checks.insert(
                    &check.id,
                    json!({
                        "step":step.id,"comparison":check.comparison,"tolerance":check.tolerance,
                        "expected":check.expected,"output":output
                    }),
                );
            }
        }
    }
    let mut inputs = resolved.variant.inputs.clone();
    if job.case.id.starts_with("journey.") {
        // The original procedure and source pins are authoring context only.
        inputs.remove("journey");
        inputs.remove("journey_sources");
    }
    Ok(json!({"variant":row.variant_id,"inputs":inputs,
              "checks":checks,"fixtures":format!("fixtures/{folder}")}))
}

/// A profile never crosses a target restriction. All variants with the same
/// restriction share setup, collection and the runner process.
pub fn render(job: &Assignment, proposal: &Proposal, targets: &[&str]) -> Result<Output> {
    proposal.validate(job, targets)?;
    let mut out = Output {
        gaps: proposal.omissions(job),
        ..Output::default()
    };
    let Some(runner) = proposal.runner else {
        return Ok(out);
    };
    let mut groups = BTreeMap::new();
    for row in &proposal.rows {
        let mut targets = row.targets.clone();
        targets.sort();
        let pin = job.restore.get(&row.variant_id);
        if let Some(pin) = pin {
            pin.check_limits(proposal, &targets)?;
        }
        let prior = pin.map(|pin| &pin.profile_id);
        groups
            .entry((targets, prior))
            .or_insert_with(Vec::new)
            .push(row);
    }
    for ((targets, _), mut rows) in groups {
        rows.sort_by_key(|r| &r.variant_id);
        let id = family_id(job, &rows)?;
        let folder = format!("tests/{id}");
        let mut bindings = vec![];
        let mut data = BTreeMap::new();
        for row in rows {
            let variant = &row.variant_id;
            let native_id = match runner {
                Runner::Pytest => format!("{folder}/test_{id}.py::test_case[{variant}]"),
                Runner::Cargo => crate::cargo::native_id(variant),
                Runner::Playwright => format!("case.spec.js › {variant}"),
            };
            data.insert(variant, row_data(job, row, &id)?);
            let binding = Binding {
                profile_id: id.clone(),
                case_id: job.case.id.clone(),
                revision: job.case.revision,
                variant_id: variant.clone(),
                native_id,
                check_ids: row.check_ids.clone(),
            };
            binding.validate()?;
            bindings.push(binding);
        }
        let args = match runner {
            Runner::Pytest => pytest(&mut out, &folder, &id, &proposal.code, &data)?,
            Runner::Cargo => crate::cargo::render(&mut out, &folder, &id, proposal, &data)?,
            Runner::Playwright => {
                crate::playwright::render(&mut out, &folder, &proposal.code, &data)?
            }
        };
        let profile = RunProfile {
            schema_version: 1,
            id: id.clone(),
            runner,
            timeout_secs: 300,
            args,
            targets,
            resources: proposal.resources.clone(),
            prerequisites: proposal.prerequisites.clone(),
            env: BTreeMap::new(),
            depends_on: vec![],
            retries: 0,
        };
        profile.collection()?;
        let selected: Vec<_> = bindings.iter().map(|b| b.native_id.clone()).collect();
        profile.execution(&selected)?;
        out.put_json(format!("bindings/{id}.json"), &bindings)?;
        out.put_json(format!("profiles/{id}.json"), &profile)?;
        for f in &proposal.fixtures {
            out.files
                .insert(format!("fixtures/{id}/{}", f.name), f.text.clone());
        }
    }
    Ok(out)
}

fn pytest(
    out: &mut Output,
    folder: &str,
    id: &str,
    code: &str,
    data: &BTreeMap<&String, Value>,
) -> Result<Vec<String>> {
    let helper = include_str!("../templates/probe.py");
    let module = format!("probe_{}", digest(helper.as_bytes()));
    out.files
        .insert(format!("tests/support/{module}.py"), helper.into());
    out.put_json(format!("{folder}/rows.json"), data)?;
    let script = format!(
        r#"{code}

import json as _json
from pathlib import Path as _Path
import sys as _sys
import pytest as _pytest

_sys.path.insert(0, str(_Path(__file__).resolve().parents[1] / "support"))
from {module} import Probe as _Probe

_rows = _json.loads(_Path(__file__).with_name("rows.json").read_text(encoding="utf-8"))


@_pytest.mark.parametrize("variant", list(_rows))
def test_case(variant, request, tmp_path):
    exercise(_Probe(request.node.nodeid, _rows[variant], tmp_path))
"#
    );
    out.files.insert(format!("{folder}/test_{id}.py"), script);
    Ok(vec![folder.into()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assignment::tests::sample, proposal::tests::proposal};

    #[test]
    fn every_target_partition_has_exact_native_ids_and_values() {
        let job = Assignment::prepare(sample(), &[], |_| unreachable!()).unwrap();
        let mut data = proposal();
        data["rows"].as_array_mut().unwrap().push(json!({
            "variant_id":"named","check_ids":["title"],"targets":["other"]
        }));
        let p: Proposal = serde_json::from_value(data).unwrap();
        let output = render(&job, &p, &["local", "other"]).unwrap();
        assert!(output.gaps.is_empty());
        let bindings: Vec<Binding> = output
            .files
            .iter()
            .filter(|(path, _)| path.starts_with("bindings/"))
            .flat_map(|(_, content)| serde_json::from_str::<Vec<Binding>>(content).unwrap())
            .collect();
        assert_eq!(bindings.len(), 2);
        for b in bindings {
            let id = b.profile_id;
            let profile: RunProfile =
                serde_json::from_str(&output.files[&format!("profiles/{id}.json")]).unwrap();
            let rows: Value =
                serde_json::from_str(&output.files[&format!("tests/{id}/rows.json")]).unwrap();
            assert_eq!(rows.as_object().unwrap().len(), 1);
            let named = b.variant_id == "named";
            assert_eq!(profile.targets, [if named { "other" } else { "local" }]);
            assert_eq!(
                b.native_id,
                format!("tests/{id}/test_{id}.py::test_case[{}]", b.variant_id)
            );
            assert_eq!(b.revision, 3);
            assert_eq!(b.check_ids, ["title"]);
            let row = &rows[&b.variant_id];
            assert_eq!(row["checks"]["title"]["expected"], row["inputs"]["title"]);
            assert!(
                output
                    .files
                    .contains_key(&format!("fixtures/{id}/sample.json"))
            );
        }
    }
}
