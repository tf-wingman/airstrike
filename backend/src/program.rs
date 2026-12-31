// A target observes facts. Only these comparisons can turn an observation into a verdict.
use super::{
    App, Error, Result,
    catalog::{Case, Inventory, Operation},
    executor::Observation,
    invalid,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub key: String,
    pub name: String,
    pub description: String,
    pub resources: Vec<String>,
    pub methods: Vec<String>,
    pub fields: Vec<String>,
    pub choices: Vec<String>,
    pub maximum: Option<u32>,
    pub timeout: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub edit: String,
    pub name: String,
    pub category: String,
    pub method: String,
    pub expected: String,
    pub tool: String,
    pub resources: Vec<String>,
    pub inputs: Vec<String>,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    field: String,
    operator: String,
    value: String,
    when: String,
}

fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}
fn distinct(keys: &[String]) -> bool {
    !keys.is_empty() && keys.iter().collect::<HashSet<_>>().len() == keys.len()
}

impl Check {
    fn applies(&self, input: &str, resource: &str) -> bool {
        self.when.is_empty() || self.when == input || self.when == resource
    }
    fn describe(&self, input: &str) -> String {
        let rhs = if self.value == "$input" {
            input
        } else {
            &self.value
        };
        let op = match self.operator.as_str() {
            "same" => "matches",
            "contains" => "contains",
            _ => "=",
        };
        format!("{} {op} {rhs}", self.field)
    }
    fn matches(&self, input: &str, facts: &BTreeMap<String, String>) -> Option<bool> {
        let actual = facts.get(&self.field)?;
        let rhs = if self.value == "$input" {
            input
        } else {
            &self.value
        };
        Some(match self.operator.as_str() {
            "equals" => actual == rhs,
            "contains" => actual.contains(rhs),
            "same" => !actual.is_empty() && actual == facts.get(rhs)?,
            _ => return None,
        })
    }
}

impl Program {
    pub fn compile(
        &self,
        inv: &Inventory,
        key: String,
        version: i32,
    ) -> std::result::Result<Case, &'static str> {
        let tool = inv
            .tools
            .iter()
            .find(|t| t.key == self.tool)
            .ok_or("Unknown observation tool.")?;
        if !text(&self.name, 120)
            || !text(&self.category, 60)
            || !text(&self.expected, 600)
            || !tool.methods.contains(&self.method)
            || !inv.methods.iter().any(|m| m.key == self.method)
        {
            return Err("Choose a supported method and a concrete expected outcome.");
        }
        if !distinct(&self.resources) || !self.resources.iter().all(|r| tool.resources.contains(r))
        {
            return Err("The tool does not support those resources.");
        }
        if !distinct(&self.inputs)
            || self.inputs.len() > 12
            || !self.inputs.iter().all(|i| {
                tool.choices.contains(i)
                    || tool.maximum.is_some_and(|max| {
                        i.parse::<u32>()
                            .is_ok_and(|n| n <= max && n.to_string() == *i)
                    })
            })
        {
            return Err("Select up to twelve distinct inputs within the tool limits.");
        }
        if self.checks.is_empty()
            || self.checks.len() > 24
            || self.checks.iter().any(|c| {
                !tool.fields.contains(&c.field)
                    || !text(&c.value, 128)
                    || (!c.when.is_empty()
                        && !self.inputs.contains(&c.when)
                        && !self.resources.contains(&c.when))
                    || match c.operator.as_str() {
                        "equals" | "contains" => false,
                        "same" => c.field == c.value || !tool.fields.contains(&c.value),
                        _ => true,
                    }
            })
        {
            return Err("Use declared fields and comparisons only.");
        }
        if matches!(self.method.as_str(), "boundary" | "property") && self.inputs.len() < 2
            || self.method == "property" && !self.checks.iter().any(|c| c.when.is_empty())
            || self.method == "metamorphic"
                && !self
                    .checks
                    .iter()
                    .any(|c| c.operator == "same" && c.when.is_empty())
        {
            return Err("The checks do not exercise the selected method.");
        }
        let mut operations = Vec::new();
        for input in &self.inputs {
            let mut expected = Vec::new();
            for resource in &self.resources {
                let checks: Vec<_> = self
                    .checks
                    .iter()
                    .filter(|c| c.applies(input, resource))
                    .map(|c| c.describe(input))
                    .collect();
                if checks.is_empty() {
                    return Err("Every input and resource needs an assertion.");
                }
                let label = inv
                    .resources
                    .iter()
                    .find(|r| &r.key == resource)
                    .ok_or("Unknown resource.")?;
                let rule = checks.join(", ");
                expected.push(if self.resources.len() > 1 {
                    format!("{} — {rule}", label.name)
                } else {
                    rule
                });
            }
            operations.push(Operation {
                key: input.clone(),
                name: format!("{} · {input}", tool.name),
                expected: expected.join(" / "),
            });
        }
        let mut case = Case {
            key,
            version,
            name: self.name.clone(),
            category: self.category.clone(),
            method: self.method.clone(),
            expected: self.expected.clone(),
            steps: operations
                .iter()
                .map(|o| format!("{} — {}", o.name, o.expected))
                .collect(),
            operations,
            source: tool.name.clone(),
            resources: self.resources.clone(),
            hosts: vec![],
            resource: None,
            timeout: tool.timeout,
            optional: false,
            active: true,
            program: Some(self.clone()),
        };
        case.hosts = super::catalog::compatible(&inv.hosts, &case);
        Ok(case)
    }

    pub fn evaluate(&self, resource: &str, mut out: Observation) -> Observation {
        if out.status != "passed" {
            return out;
        }
        let mut evidence = Vec::new();
        let mut mismatch = None;
        for input in &self.inputs {
            let Some(row) = out.facts.get(input) else {
                return Observation::blocked("The tool omitted an input observation.");
            };
            let mut passed = true;
            for check in self.checks.iter().filter(|c| c.applies(input, resource)) {
                let Some(ok) = check.matches(input, row) else {
                    return Observation::blocked("The tool omitted a required observation.");
                };
                let line = format!(
                    "{input} · expected {} · observed {}",
                    check.describe(input),
                    row[&check.field]
                );
                if !ok {
                    passed = false;
                    mismatch.get_or_insert(line.clone());
                }
                evidence.push(line);
            }
            evidence.push(format!("{} {input}", if passed { "PASS" } else { "FAIL" }));
        }
        if let Some(reason) = mismatch {
            out.summary = reason;
            out.status = "failed".into();
        } else {
            out.summary = if self.inputs.len() == 1 {
                "All assertions passed.".into()
            } else {
                format!("All assertions passed for {} inputs.", self.inputs.len())
            };
        }
        out.evidence.push_str(&format!("\n{}", evidence.join("\n")));
        out
    }
}

// Approval refers to a server-held draft. The client never supplies executable code.
pub async fn approve(State(app): State<App>, Path(id): Path<Uuid>) -> Result<Json<Case>> {
    let _guard = app.planning.lock().await;
    let case = app
        .drafts
        .lock()
        .await
        .iter()
        .find(|(token, _)| *token == id)
        .map(|(_, case)| case.clone())
        .ok_or(invalid("This draft expired. Request a new proposal."))?;
    let inv = app.catalog.inventory(&app.db).await?;
    validate_revision(&inv, &case).map_err(invalid)?;
    let inserted = sqlx::query(
        "INSERT INTO testing.case_revision(target_key,case_key,version,program)
        VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING",
    )
    .bind(&inv.key)
    .bind(&case.key)
    .bind(case.version)
    .bind(sqlx::types::Json(&case.program))
    .execute(&app.db)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(Error(
            StatusCode::CONFLICT,
            "This version has already been saved.",
        ));
    }
    app.drafts.lock().await.retain(|(token, _)| *token != id);
    Ok(Json(case))
}

pub fn validate_revision(inv: &Inventory, case: &Case) -> std::result::Result<(), &'static str> {
    if !inv.runnable(case)
        || case.hosts.is_empty()
        || case.hosts != super::catalog::compatible(&inv.hosts, case)
    {
        return Err("The method or resource selection has changed. Review a new draft.");
    }
    let old = inv.cases.iter().find(|c| c.key == case.key);
    if !matches!((old, case.version), (None, 1))
        && !old.is_some_and(|c| c.active && c.program.is_some() && c.version + 1 == case.version)
    {
        return Err("The case has changed. Request an updated draft.");
    }
    if inv
        .cases
        .iter()
        .any(|c| c.key != case.key && c.name.trim().eq_ignore_ascii_case(case.name.trim()))
    {
        return Err("A case with this name already exists.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use serde_json::json;

    fn sample() -> (Inventory, Program) {
        let inv = Catalog::load("targets/lurker".into()).unwrap().base;
        let p = serde_json::from_value(json!({
            "edit":"","name":"Test length","category":"CLI","method":"boundary",
            "expected":"Length matches","tool":"passphrase","resources":["cli"],"inputs":["1","2"],
            "checks":[{"field":"length","operator":"equals","value":"$input","when":""}]
        }))
        .unwrap();
        (inv, p)
    }

    #[test]
    fn proposals_only_use_declared_tools_resources_and_checks() {
        let (inv, p) = sample();
        let case = p.compile(&inv, "demo".into(), 1).unwrap();
        assert_eq!(case.hosts, ["fedora", "opensuse", "netbsd"]);
        assert!(validate_revision(&inv, &case).is_ok());
        for invalid in [
            json!({"tool":"shell"}),
            json!({"inputs":["1","2;id"]}),
            json!({"inputs":["1","4098"]}),
            json!({"resources":["desktop"]}),
            json!({"method":"made-up"}),
            json!({"checks":[]}),
            json!({"checks":[{"field":"length","operator":"equals","value":"2","when":"2"}]}),
            json!({"checks":[{"field":"length","operator":"same","value":"length","when":""}]}),
        ] {
            let mut value = json!(p);
            value
                .as_object_mut()
                .unwrap()
                .extend(invalid.as_object().unwrap().clone());
            let bad: Program = serde_json::from_value(value).unwrap();
            assert!(bad.compile(&inv, "demo".into(), 1).is_err());
        }
    }

    #[test]
    fn decisions_use_evidence_and_preserve_failures() {
        let (_, p) = sample();
        let mut out: Observation = serde_json::from_value(json!({
            "status":"passed","summary":"observed","revision":"v1","evidence":"",
            "facts":{"1":{"length":"1"},"2":{"length":"2"}}
        }))
        .unwrap();
        out = p.evaluate("cli", out);
        assert_eq!(out.status, "passed");
        out.facts
            .get_mut("2")
            .unwrap()
            .insert("length".into(), "3".into());
        out = p.evaluate("cli", out);
        assert_eq!(out.status, "failed");
        assert!(out.summary.contains("observed 3"));
        out.facts.clear();
        out = p.evaluate("cli", out);
        assert_eq!(out.status, "failed");
        out.status = "passed".into();
        assert_eq!(p.evaluate("cli", out).status, "blocked");
    }

    #[test]
    fn stale_review_cannot_replace_a_newer_version() {
        let (mut inv, p) = sample();
        let original = p.compile(&inv, "demo".into(), 1).unwrap();
        inv.cases.push(original.clone());
        assert!(validate_revision(&inv, &original).is_err());
        let revised = p.compile(&inv, "demo".into(), 2).unwrap();
        assert!(validate_revision(&inv, &revised).is_ok());
        inv.hosts[1].disabled.push("cli".into());
        assert!(validate_revision(&inv, &revised).is_err());
    }
}
