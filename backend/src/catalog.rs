use super::program::{Program, Tool};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::{collections::HashSet, fs, path::PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct Method {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub enabled: bool,
}

// The catalog is code-owned. Targets can use an existing method, never define one.
fn methods() -> Vec<Method> {
    vec![
        Method {
            key: "example",
            name: "Example-based",
            description: "Check a specific workflow against its expected result.",
            enabled: true,
        },
        Method {
            key: "boundary",
            name: "Boundary value",
            description: "Check behavior at a limit and on either side of it.",
            enabled: true,
        },
        Method {
            key: "property",
            name: "Property-based",
            description: "Generate inputs and check a rule that must hold for each one.",
            enabled: true,
        },
        Method {
            key: "metamorphic",
            name: "Metamorphic",
            description: "Change the input and check how the output should change or stay the same.",
            enabled: false,
        },
    ]
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub key: String,
    pub name: String,
    pub detail: String,
    pub resources: Vec<String>,
    #[serde(skip_deserializing)]
    pub disabled: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub key: String,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub key: String,
    pub name: String,
    pub expected: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    #[serde(skip_deserializing)]
    pub version: i32,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
    pub key: String,
    pub name: String,
    pub category: String,
    pub method: String,
    pub expected: String,
    pub steps: Vec<String>,
    pub source: String,
    pub resources: Vec<String>,
    #[serde(default)]
    pub operations: Vec<Operation>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub resource: Option<Resource>,
    #[serde(skip_deserializing)]
    pub hosts: Vec<String>,
    pub timeout: u64,
    #[serde(default)]
    pub optional: bool,
    #[serde(skip_deserializing)]
    pub active: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub key: String,
    pub name: String,
    pub cases: Vec<Case>,
    pub hosts: Vec<Host>,
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(skip_deserializing)]
    pub methods: Vec<Method>,
}

pub struct Catalog {
    pub directory: PathBuf,
    pub base: Inventory,
    runner: Vec<u8>,
    manifest: Vec<u8>,
}

fn slug(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.as_bytes()[0].is_ascii_lowercase()
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn unique(keys: &[String]) -> bool {
    !keys.is_empty() && keys.iter().collect::<HashSet<_>>().len() == keys.len()
}

impl Catalog {
    pub fn load(directory: PathBuf) -> Result<Self> {
        let manifest = fs::read(directory.join("target.json"))?;
        let mut base: Inventory = serde_json::from_slice(&manifest)?;
        base.validate()?;
        let runner = fs::read(directory.join("runner.py"))?;
        Ok(Self {
            directory,
            base,
            runner,
            manifest,
        })
    }

    pub fn unchanged(&self) -> bool {
        fs::read(self.directory.join("runner.py")).is_ok_and(|data| data == self.runner)
            && fs::read(self.directory.join("target.json")).is_ok_and(|data| data == self.manifest)
    }

    pub async fn inventory(&self, pool: &PgPool) -> sqlx::Result<Inventory> {
        let mut view = self.base.clone();
        let settings: Vec<(String, bool)> = sqlx::query_as(
            "SELECT method_key, enabled FROM testing.method_setting WHERE target_key = $1",
        )
        .bind(&view.key)
        .fetch_all(pool)
        .await?;
        for (key, enabled) in settings {
            if let Some(m) = view.methods.iter_mut().find(|m| m.key == key) {
                m.enabled = enabled;
            }
        }
        let programs: Vec<(String, i32, sqlx::types::Json<Program>)> = sqlx::query_as(
            "SELECT DISTINCT ON (case_key) case_key,version,program FROM testing.case_revision
             WHERE target_key=$1 ORDER BY case_key,version DESC",
        )
        .bind(&view.key)
        .fetch_all(pool)
        .await?;
        for (key, version, program) in programs {
            let case = program
                .compile(&view, key, version)
                .map_err(|e| sqlx::Error::Protocol(e.into()))?;
            view.cases.push(case);
        }
        let cases: Vec<(String, bool)> = sqlx::query_as(
            "SELECT case_key, active FROM testing.case_setting WHERE target_key = $1",
        )
        .bind(&view.key)
        .fetch_all(pool)
        .await?;
        for (key, active) in cases {
            if let Some(c) = view.cases.iter_mut().find(|c| c.key == key) {
                c.active = active;
            }
        }
        let disabled:Vec<(String,String)> = sqlx::query_as("SELECT host_key,resource_key FROM testing.resource_setting WHERE target_key=$1 AND NOT enabled")
            .bind(&view.key).fetch_all(pool).await?;
        for (host, resource) in disabled {
            if let Some(h) = view.hosts.iter_mut().find(|h| h.key == host) {
                h.disabled.push(resource);
            }
        }
        for test in &mut view.cases {
            test.hosts = compatible(&view.hosts, test);
        }
        Ok(view)
    }
}

pub fn compatible(hosts: &[Host], test: &Case) -> Vec<String> {
    hosts
        .iter()
        .filter(|h| {
            h.resources
                .iter()
                .any(|r| test.resources.contains(r) && !h.disabled.contains(r))
        })
        .map(|h| h.key.clone())
        .collect()
}

impl Inventory {
    fn validate(&mut self) -> Result<()> {
        ensure!(
            slug(&self.key) && !self.name.trim().is_empty(),
            "Invalid target"
        );
        ensure!(!self.cases.is_empty(), "No tests in target");
        let mut resources = HashSet::new();
        for r in &self.resources {
            ensure!(
                slug(&r.key) && resources.insert(&r.key) && !r.name.trim().is_empty(),
                "Invalid resource {}",
                r.key
            );
        }
        let mut hosts = HashSet::new();
        for host in &self.hosts {
            ensure!(
                unique(&host.resources) && host.resources.iter().all(|r| resources.contains(r)),
                "Invalid resources for {}",
                host.key
            );
            ensure!(
                slug(&host.key) && hosts.insert(&host.key) && !host.name.trim().is_empty(),
                "Invalid or duplicate host {}",
                host.key
            );
        }
        let mut tools = HashSet::new();
        for t in &self.tools {
            ensure!(
                slug(&t.key)
                    && tools.insert(&t.key)
                    && unique(&t.resources)
                    && t.resources.iter().all(|k| resources.contains(k))
                    && unique(&t.fields)
                    && unique(&t.methods)
                    && t.methods
                        .iter()
                        .all(|k| methods().iter().any(|m| m.key == k))
                    && (1..=1200).contains(&t.timeout)
                    && (!t.choices.is_empty() || t.maximum.is_some())
                    && t.choices.iter().all(|c| slug(c)),
                "Invalid tool {}",
                t.key
            );
        }
        let mut keys = HashSet::new();
        self.methods = methods();
        for test in &mut self.cases {
            ensure!(
                slug(&test.key) && keys.insert(&test.key),
                "Invalid or duplicate test {}",
                test.key
            );
            ensure!(
                self.methods.iter().any(|m| m.key == test.method),
                "Unsupported method {}",
                test.method
            );
            test.hosts = compatible(&self.hosts, test);
            if test.operations.is_empty() {
                test.operations.push(Operation {
                    key: "check".into(),
                    name: test.name.clone(),
                    expected: test.expected.clone(),
                });
            }
            ensure!(
                unique(&test.resources)
                    && test.resources.iter().all(|r| resources.contains(r))
                    && !test.hosts.is_empty(),
                "Invalid resources for {}",
                test.key
            );
            ensure!(
                (1..=1200).contains(&test.timeout),
                "Invalid timeout for {}",
                test.key
            );
            ensure!(
                !test.steps.is_empty()
                    && test
                        .steps
                        .iter()
                        .chain([&test.name, &test.expected, &test.source, &test.category])
                        .all(|s| !s.trim().is_empty() && !s.contains('\0')),
                "Incomplete test {}",
                test.key
            );
            test.active = !test.optional;
        }
        self.methods.retain(|m| {
            self.cases.iter().any(|c| c.method == m.key)
                || self
                    .tools
                    .iter()
                    .any(|t| t.methods.iter().any(|k| k == m.key))
        });
        Ok(())
    }

    pub fn runnable(&self, case: &Case) -> bool {
        case.active
            && !case.hosts.is_empty()
            && self
                .methods
                .iter()
                .any(|m| m.key == case.method && m.enabled)
    }

    pub fn plan(
        &self,
        cases: &[String],
        assignments: &[String],
    ) -> Result<Vec<(Case, Host)>, &'static str> {
        if !unique(cases) || !unique(assignments) {
            return Err("Select distinct tests and resources.");
        }
        let mut plan = Vec::new();
        for key in cases {
            let test = self
                .cases
                .iter()
                .find(|c| c.key == *key && self.runnable(c))
                .ok_or("A selected case is no longer enabled. Refresh the selection.")?;
            let before = plan.len();
            for host in &self.hosts {
                for resource in &self.resources {
                    if host.resources.contains(&resource.key)
                        && !host.disabled.contains(&resource.key)
                        && test.resources.contains(&resource.key)
                        && assignments.contains(&format!("{}/{}", host.key, resource.key))
                    {
                        let mut variant = test.clone();
                        variant.resource = Some(resource.clone());
                        plan.push((variant, host.clone()));
                    }
                }
            }
            if before == plan.len() {
                return Err("Every selected case needs a compatible host.");
            }
        }
        if assignments.iter().any(|key| {
            !plan
                .iter()
                .any(|(t, h)| format!("{}/{}", h.key, t.resource.as_ref().unwrap().key) == *key)
        }) {
            return Err("A resource is disabled or incompatible. Refresh the selection.");
        }
        if plan.len() > 100 {
            return Err("Select at most 100 case and resource combinations.");
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Inventory {
        serde_json::from_value(serde_json::json!({
            "key":"sample","name":"Sample","hosts":[{"key":"one","name":"One","detail":"local","resources":["file"]}],"resources":[{"key":"file","name":"File","detail":"Temporary"}],
            "cases":[{"key":"read","name":"Read","category":"Files","method":"example",
                "expected":"bytes match","steps":["read"],"source":"read.py","resources":["file"],"timeout":5}]
        })).unwrap()
    }

    #[test]
    fn only_registered_methods_and_hosts() {
        let mut inventory = sample();
        inventory.cases[0].method = "invented".into();
        assert!(inventory.validate().is_err());
        let mut inventory = sample();
        inventory.cases[0].resources.push("unknown".into());
        assert!(inventory.validate().is_err());
    }

    #[test]
    fn plan_is_explicit_and_frozen() {
        let mut inventory = sample();
        inventory.validate().unwrap();
        let cases = ["read".into()];
        let hosts = ["one/file".into()];
        let plan = inventory.plan(&cases, &hosts).unwrap();
        assert!(
            inventory
                .plan(&cases, &["one/file".into(), "one/file".into()])
                .is_err()
        );
        assert!(inventory.plan(&cases, &["unknown".into()]).is_err());
        assert!(inventory.plan(&[], &hosts).is_err());
        inventory.hosts[0].disabled.push("file".into());
        assert!(inventory.plan(&cases, &hosts).is_err());
        inventory.hosts[0].disabled.clear();
        assert_eq!(plan[0].0.resource.as_ref().unwrap().name, "File");
        inventory.methods[0].enabled = false;
        assert!(inventory.plan(&cases, &hosts).is_err());
        inventory.cases[0].expected.clear();
        assert_eq!(plan[0].0.expected, "bytes match");
    }
}
