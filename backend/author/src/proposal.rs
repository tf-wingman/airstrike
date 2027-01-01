use std::collections::BTreeSet;

use airstrike_discovery::{credential_path, redact};
use airstrike_runner::Runner;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Assignment;

/// A writer supplies product operations and claims which observations its
/// code makes. The backend alone assigns file paths, native IDs and commands.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub case_id: String,
    pub revision: u32,
    pub runner: Option<Runner>,
    pub code: String,
    pub rows: Vec<Row>,
    pub fixtures: Vec<Fixture>,
    pub crates: Vec<Dependency>,
    pub prerequisites: Vec<String>,
    pub resources: Vec<String>,
    pub gaps: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub variant_id: String,
    pub check_ids: Vec<String>,
    pub targets: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub name: String,
    pub text: String,
}

/// Only path dependencies in the read-only product source are supported.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub name: String,
    pub path: String,
}

fn name(value: &str, punctuation: &[u8]) -> bool {
    value.len() <= 128
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || punctuation.contains(&b))
}

impl Proposal {
    /// Verify authority before the serializer considers a single file.
    pub fn validate(&self, job: &Assignment, authorized_targets: &[&str]) -> Result<()> {
        ensure!(
            self.case_id == job.case.id && self.revision == job.case.revision,
            "Wrong case ID or revision"
        );
        ensure!(
            redact(&self.code) == self.code && self.gaps.iter().all(|s| redact(s) == *s),
            "Use synthetic data and remove credential-like fields in code or notes."
        );
        let Some(runner) = self.runner else {
            ensure!(
                self.code.is_empty()
                    && self.rows.is_empty()
                    && self.fixtures.is_empty()
                    && self.crates.is_empty()
                    && self.gaps.iter().any(|g| !g.trim().is_empty()),
                "An unimplemented case must have a reason and no code or bindings"
            );
            return Ok(());
        };
        let signature = match runner {
            Runner::Pytest => "def exercise(probe)",
            Runner::Cargo => "fn exercise(probe: &Probe)",
            Runner::Playwright => "async function exercise(probe, page)",
        };
        ensure!(
            self.code.contains(signature) && self.code.contains("probe.check("),
            "Provide {signature} and record each observation with probe.check(...)"
        );
        ensure!(
            !self.code.contains('\0') && self.code.len() <= 256 * 1024,
            "Invalid script size or NUL in code"
        );
        ensure!(
            !self.rows.is_empty(),
            "Supply the implemented variant IDs and check IDs"
        );
        let mut seen = BTreeSet::new();
        for row in &self.rows {
            let id = &row.variant_id;
            let allowed = job
                .automated
                .get(id)
                .with_context(|| format!("Unassigned variant {id}"))?;
            ensure!(seen.insert(id), "Duplicate variant {id}");
            ensure!(!row.check_ids.is_empty(), "No checks for {id}");
            let mut unique = BTreeSet::new();
            for check in &row.check_ids {
                ensure!(
                    allowed.contains(check) && unique.insert(check),
                    "Unassigned or repeated check {check} in {id}"
                );
            }
            ensure!(
                row.targets
                    .iter()
                    .all(|t| authorized_targets.contains(&t.as_str())),
                "Variant {id} names a target outside the assignment"
            );
        }
        let mut seen = BTreeSet::new();
        for fixture in &self.fixtures {
            ensure!(
                name(&fixture.name, b"-_.")
                    && seen.insert(fixture.name.to_lowercase())
                    && matches!(
                        fixture.name.rsplit_once('.').map(|(_, s)| s),
                        Some("txt" | "json" | "csv" | "xml" | "html" | "yaml" | "dat")
                    ),
                "Use unique fixture file names without directories"
            );
            ensure!(
                !fixture.text.contains('\0') && fixture.text.len() <= 256 * 1024,
                "Invalid fixture text"
            );
            ensure!(
                !credential_path(&fixture.name) && redact(&fixture.text) == fixture.text,
                "Replace credential-like fixture names and data."
            );
            if fixture.name.ends_with(".json") {
                serde_json::from_str::<Value>(&fixture.text).context("Invalid fixture JSON")?;
            }
        }
        let mut crates = BTreeSet::new();
        for dep in &self.crates {
            ensure!(
                runner == Runner::Cargo
                    && name(&dep.name, b"-_")
                    && crates.insert(&dep.name)
                    && (dep.path == "." || dep.path.split('/').all(|p| name(p, b"-_."))),
                "Cargo dependencies must be unique names and relative product directories"
            );
        }
        Ok(())
    }

    /// Missing claims stay visible even when the model forgets to mention one.
    pub fn omissions(&self, job: &Assignment) -> Vec<String> {
        let mut gaps: Vec<_> = self
            .gaps
            .iter()
            .map(|g| format!("{} / {g}", self.case_id))
            .collect();
        for (variant, checks) in &job.automated {
            let row = self.rows.iter().find(|r| &r.variant_id == variant);
            let missing: Vec<_> = checks
                .iter()
                .filter(|c| !row.is_some_and(|r| r.check_ids.contains(c)))
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                gaps.push(format!(
                    "{} / {variant} has no implementation for {}.",
                    self.case_id,
                    missing.join(", ")
                ));
            }
        }
        gaps
    }
}

/// Strict Codex JSON schema. IDs and constraints are checked a second time
/// against the actual assignment by the Rust consumer.
pub fn schema() -> Value {
    fn object(properties: Value) -> Value {
        let required: Vec<_> = properties.as_object().unwrap().keys().collect();
        json!({"type":"object","required":required,"properties":properties,"additionalProperties":false})
    }
    fn array(items: Value) -> Value {
        json!({"type":"array","items":items})
    }
    let text = json!({"type":"string"});
    let strings = array(text.clone());
    let proposal = object(json!({
        "case_id":text, "revision":{"type":"integer"},
        "runner":{"type":["string","null"],"enum":["pytest","cargo","playwright",null]},
        "code":text,
        "rows":array(object(json!({"variant_id":text,"check_ids":strings,"targets":strings}))),
        "fixtures":array(object(json!({"name":text,"text":text}))),
        "crates":array(object(json!({"name":text,"path":text}))),
        "prerequisites":strings, "resources":strings, "gaps":strings
    }));
    object(json!({"implementations":array(proposal),"requested_reads":strings}))
}

// A second writer only sees cases that the first left unbound. Keep every
// existing implementation intact and leave ambiguous replacements for review.
pub fn fill_unbound(rows: &mut [Value], follow_up: &Value) {
    let Some(candidates) = follow_up["implementations"].as_array() else {
        return;
    };
    for row in rows.iter_mut().filter(|r| r["runner"].is_null()) {
        let mut matches = candidates
            .iter()
            .filter(|r| r["case_id"] == row["case_id"] && r["revision"] == row["revision"]);
        if let Some(candidate) = matches.next()
            && matches.next().is_none()
            && !candidate["runner"].is_null()
        {
            *row = candidate.clone();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assignment::tests::sample;

    pub(crate) fn proposal() -> Value {
        json!({
            "case_id":"save","revision":3,"runner":"pytest",
            "code":"def exercise(probe):\n    probe.check('title', read_title())",
            "rows":[{"variant_id":"empty","check_ids":["title"],"targets":["local"]}],
            "fixtures":[{"name":"sample.json","text":"{}"}],
            "prerequisites":[], "resources":[], "crates":[], "gaps":[]
        })
    }

    #[test]
    fn extra_evidence_only_fills_unambiguous_missing_work() {
        let mut rows = vec![proposal()];
        for id in ["missing", "duplicate", "stale"] {
            rows.push(json!({"case_id":id, "revision":3, "runner":null}));
        }
        fill_unbound(
            &mut rows,
            &json!({"implementations":[
                {"case_id":"save", "revision":3, "runner":"cargo"},
                {"case_id":"missing", "revision":3, "runner":"pytest"},
                {"case_id":"duplicate", "revision":3, "runner":"pytest"},
                {"case_id":"duplicate", "revision":3, "runner":"cargo"},
                {"case_id":"stale", "revision":2, "runner":"pytest"}
            ]}),
        );
        assert_eq!(rows[0], proposal());
        assert_eq!(rows[1]["runner"], "pytest");
        assert!(rows[2]["runner"].is_null());
        assert!(rows[3]["runner"].is_null());
    }

    #[test]
    fn extra_evidence_updates_only_valid_unbound_reasons() {
        let first = json!({
            "case_id":"save","revision":3,"runner":null,"code":"","rows":[],"fixtures":[],
            "prerequisites":[],"resources":[],"crates":[],"gaps":["Requested the save definition."]
        });
        let mut updated = first.clone();
        updated["gaps"] = json!(["The save function requires a live account."]);
        let mut rows = [first.clone()];
        fill_unbound(&mut rows, &json!({"implementations":[updated]}));
        assert_eq!(rows[0], updated);

        for (field, bad) in [
            ("revision", json!(4)),
            ("code", json!("side_effect()")),
            ("gaps", json!([])),
            ("gaps", json!(["  "])),
            ("gaps", json!(["{\"token\":\"example\"}"])),
            ("gaps", json!([1])),
        ] {
            let mut invalid = updated.clone();
            invalid[field] = bad;
            let mut rows = [first.clone()];
            fill_unbound(&mut rows, &json!({"implementations":[invalid]}));
            assert_eq!(rows[0], first, "{field}");
        }
        let mut rows = [first.clone()];
        fill_unbound(&mut rows, &json!({"implementations":[updated,updated]}));
        assert_eq!(rows[0], first);
    }

    #[test]
    fn preserve_absent_checks_as_gaps() {
        let job = Assignment::prepare(sample(), &[], |_| unreachable!()).unwrap();
        let p: Proposal = serde_json::from_value(proposal()).unwrap();
        p.validate(&job, &["local"]).unwrap();
        assert!(p.omissions(&job)[0].contains("named"));
        assert!(p.validate(&job, &["other"]).is_err());
    }

    #[test]
    fn reject_role_and_assignment_violations() {
        let job = Assignment::prepare(sample(), &[], |_| unreachable!()).unwrap();
        for (path, bad) in [
            ("/revision", json!(4)),
            ("/case_id", json!("other")),
            ("/code", json!("pass")),
            ("/rows/0/variant_id", json!("unknown")),
            ("/rows/0/check_ids", json!(["icon"])),
            ("/rows/0/check_ids", json!(["state"])),
            ("/rows/0/check_ids", json!(["title", "title"])),
            ("/fixtures/0/name", json!("../assets.json")),
            ("/fixtures/0/name", json!(".git")),
            ("/fixtures/0/name", json!("credentials.json")),
            ("/fixtures/0/text", json!("{\"token\":\"example\"}")),
            ("/fixtures/0/name", json!("output.log")),
            ("/fixtures/0/text", json!("[oops")),
            ("/crates", json!([{"name":"product","path":"../private"}])),
        ] {
            let mut p = proposal();
            *p.pointer_mut(path).unwrap() = bad;
            let p: Proposal = serde_json::from_value(p).unwrap();
            assert!(p.validate(&job, &["local"]).is_err(), "{path}");
        }
        let mut p = proposal();
        p["command"] = json!("custom");
        assert!(serde_json::from_value::<Proposal>(p).is_err());
    }
}
