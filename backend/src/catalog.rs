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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub key: String,
    pub name: String,
    pub category: String,
    pub method: String,
    pub expected: String,
    pub steps: Vec<String>,
    pub source: String,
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
        Ok(view)
    }
}

impl Inventory {
    fn validate(&mut self) -> Result<()> {
        ensure!(
            slug(&self.key) && !self.name.trim().is_empty(),
            "Invalid target"
        );
        ensure!(!self.cases.is_empty(), "No tests in target");
        let mut hosts = HashSet::new();
        for host in &self.hosts {
            ensure!(
                slug(&host.key) && hosts.insert(&host.key) && !host.name.trim().is_empty(),
                "Invalid or duplicate host {}",
                host.key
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
            ensure!(
                unique(&test.hosts) && test.hosts.iter().all(|h| hosts.contains(h)),
                "Invalid hosts for {}",
                test.key
            );
            ensure!(
                (1..=600).contains(&test.timeout),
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
        self.methods
            .retain(|m| self.cases.iter().any(|c| c.method == m.key));
        Ok(())
    }

    pub fn runnable(&self, case: &Case) -> bool {
        case.active
            && self
                .methods
                .iter()
                .any(|m| m.key == case.method && m.enabled)
    }

    pub fn plan(
        &self,
        cases: &[String],
        hosts: &[String],
    ) -> Result<Vec<(Case, Host)>, &'static str> {
        if !unique(cases) || !unique(hosts) {
            return Err("Select distinct tests and hosts.");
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
                if hosts.contains(&host.key) && test.hosts.contains(&host.key) {
                    plan.push((test.clone(), host.clone()));
                }
            }
            if before == plan.len() {
                return Err("Every selected case needs a compatible host.");
            }
        }
        if hosts
            .iter()
            .any(|key| !plan.iter().any(|(_, h)| h.key == *key))
        {
            return Err("A selected host cannot run any of these tests.");
        }
        if plan.len() > 100 {
            return Err("Select at most 100 case and host combinations.");
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Inventory {
        serde_json::from_value(serde_json::json!({
            "key":"sample","name":"Sample","hosts":[{"key":"one","name":"One","detail":"local"}],
            "cases":[{"key":"read","name":"Read","category":"Files","method":"example",
                "expected":"bytes match","steps":["read"],"source":"read.py","hosts":["one"],"timeout":5}]
        })).unwrap()
    }

    #[test]
    fn only_registered_methods_and_hosts() {
        let mut inventory = sample();
        inventory.cases[0].method = "invented".into();
        assert!(inventory.validate().is_err());
        let mut inventory = sample();
        inventory.cases[0].hosts.push("unknown".into());
        assert!(inventory.validate().is_err());
    }

    #[test]
    fn plan_is_explicit_and_frozen() {
        let mut inventory = sample();
        inventory.validate().unwrap();
        let cases = ["read".into()];
        let hosts = ["one".into()];
        let plan = inventory.plan(&cases, &hosts).unwrap();
        assert!(
            inventory
                .plan(&cases, &["one".into(), "one".into()])
                .is_err()
        );
        assert!(inventory.plan(&cases, &["unknown".into()]).is_err());
        assert!(inventory.plan(&[], &hosts).is_err());
        inventory.methods[0].enabled = false;
        assert!(inventory.plan(&cases, &hosts).is_err());
        inventory.cases[0].expected.clear();
        assert_eq!(plan[0].0.expected, "bytes match");
    }
}
