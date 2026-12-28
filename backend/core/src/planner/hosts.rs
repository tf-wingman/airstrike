use super::capabilities::{Grants, Need};
use airstrike_model::{Assignment, Definition, Host, Labels, Resource, TestCase};
use std::collections::BTreeMap;

// A pin intentionally narrows the matrix by known identity and platform.
// Missing metadata is a placement blocker, never proof of incompatibility.
pub(super) fn attribute<'a>(host: &'a Host, key: &str) -> Option<&'a str> {
    match key {
        "host" => Some(&host.key),
        "platform" => Some(&host.platform),
        "architecture" => Some(&host.architecture),
        _ => None,
    }
}

pub struct Inventory<'a> {
    hosts: &'a [Host],
    resources: BTreeMap<&'a str, &'a Resource>,
    pin: &'a str,
    grants: Grants<'a>,
}

impl<'a> Inventory<'a> {
    pub fn new(def: &'a Definition, pin: &'a str, grants: Grants<'a>) -> Self {
        Self {
            hosts: &def.hosts,
            resources: def.resources.iter().map(|r| (r.key.as_str(), r)).collect(),
            pin,
            grants,
        }
    }

    /// Add placements to one assignment, regardless of interchangeable Host count.
    pub fn place(&self, test: &TestCase, assignment: &mut Assignment) -> Result<(), String> {
        assignment.hosts.clear();
        assignment.build_hosts.clear();
        let needs = self.grants.test_needs(test, assignment)?;
        let mut rejected = Vec::new();
        let mut build_rejected = Vec::new();
        for host in self.hosts {
            if !test.build.is_empty() && host.build && !host.disabled && !host.binding.is_empty() {
                match self
                    .grants
                    .check(host, &[Need::Command("build", &test.build)])
                {
                    Ok(()) => assignment.build_hosts.push(host.key.clone()),
                    Err(reason) if build_rejected.len() < 3 => {
                        build_rejected.push(format!("{} {reason}", host.key));
                    }
                    Err(_) => {}
                }
            }
            if (self.pin.is_empty() && !host.test) || (!self.pin.is_empty() && self.pin != host.key)
            {
                continue;
            }
            match self
                .check(host, test, &assignment.config)
                .and_then(|()| self.grants.check(host, &needs))
            {
                Ok(()) => assignment.hosts.push(host.key.clone()),
                Err(reason) if rejected.len() < 3 => {
                    rejected.push(format!("{} {reason}", host.key))
                }
                Err(_) => {}
            }
        }
        let mut blockers = Vec::new();
        if assignment.hosts.is_empty() {
            blockers.push(if rejected.is_empty() {
                "No test Host is enrolled".into()
            } else {
                format!("No eligible test Host ({})", rejected.join(", "))
            });
        }
        if !test.build.is_empty() && assignment.build_hosts.is_empty() {
            blockers.push(if build_rejected.is_empty() {
                "No enabled build Host with a binding".into()
            } else {
                format!("No eligible build Host ({})", build_rejected.join(", "))
            });
        }
        assignment.blocked = blockers.join(". ");
        Ok(())
    }

    fn check(&self, host: &Host, test: &TestCase, config: &Labels) -> Result<(), String> {
        if !host.test {
            return Err("has no test role".into());
        }
        if host.disabled || host.binding.is_empty() {
            return Err("is disabled or unbound".into());
        }
        if !test.hosts.is_empty() && !test.hosts.contains(&host.key) {
            return Err("is outside the case's allowed Hosts".into());
        }
        for (key, value) in config {
            if attribute(host, key).is_some_and(|v| v != value) {
                return Err(format!("does not match {key}"));
            }
        }
        for (key, value) in &test.labels {
            if host.labels.get(key) != Some(value) {
                return Err(format!("does not match label {key}"));
            }
        }
        for (key, count) in &test.claims {
            let available = match self.resources.get(key.as_str()) {
                Some(r) if r.disabled || (!r.hosts.is_empty() && !r.hosts.contains(&host.key)) => 0,
                Some(r) => r.capacity,
                None => host.capacity.get(key).copied().unwrap_or_default(),
            };
            if *count > available {
                return Err(format!("provides {available} of {count} required {key}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_constrains_test_placement_and_respects_shared_inventory() {
        let mut def = Definition {
            hosts: ["alpha", "beta"]
                .map(|key| Host {
                    key: key.into(),
                    binding: key.into(),
                    test: true,
                    build: key == "beta",
                    capacity: [("ram".into(), 8), ("account".into(), 1)].into(),
                    ..Host::default()
                })
                .into(),
            ..Definition::default()
        };
        def.resources.push(Resource {
            key: "account".into(),
            capacity: 1,
            hosts: vec!["alpha".into()],
            ..Resource::default()
        });
        let case = TestCase {
            claims: [("ram".into(), 8), ("account".into(), 1)].into(),
            build: "compile".into(),
            ..TestCase::default()
        };
        let mut job = Assignment::default();
        Inventory::new(&def, "alpha", Grants::default())
            .place(&case, &mut job)
            .unwrap();
        assert_eq!(job.hosts, ["alpha"]);
        assert_eq!(job.build_hosts, ["beta"]);
        assert!(job.blocked.is_empty());
        let mut blocked = Assignment::default();
        Inventory::new(&def, "beta", Grants::default())
            .place(&case, &mut blocked)
            .unwrap();
        assert!(blocked.hosts.is_empty());
        assert!(blocked.blocked.contains("account"));
    }
}
