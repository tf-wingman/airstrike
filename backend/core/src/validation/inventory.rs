use std::collections::BTreeSet;

use airstrike_model::Definition;

use super::{index, limits, references, valid_key};

pub(super) fn check(d: &Definition) -> Result<(), String> {
    let hosts = index("host", &d.hosts, limits::HOSTS, |v| &v.key)?;
    index("resource", &d.resources, limits::RESOURCES, |v| &v.key)?;
    let mut bindings = BTreeSet::new();
    for host in &d.hosts {
        if !host.disabled && !host.build && !host.test {
            return Err(format!("Host '{}' needs a build or test role", host.key));
        }
        if !host.binding.is_empty() {
            if !valid_key(&host.binding) {
                return Err(format!("Invalid binding for host '{}'", host.key));
            }
            // Even a disabled Host retains its dedication. The enrollment
            // transaction separately enforces identity across aliases and Targets.
            if !bindings.insert(&host.binding) {
                return Err(format!("Host '{}' reuses another host's binding", host.key));
            }
        }
        if host
            .labels
            .keys()
            .chain(host.capacity.keys())
            .any(|k| !valid_key(k))
        {
            return Err(format!(
                "Invalid label or capacity key on host '{}'",
                host.key
            ));
        }
    }
    for resource in &d.resources {
        references("host", &resource.hosts, &hosts)
            .map_err(|e| format!("{e} in resource '{}'", resource.key))?;
    }
    for case in &d.cases {
        references("host", &case.hosts, &hosts)
            .map_err(|e| format!("{e} in case '{}'", case.key))?;
        // Missing capacity is a placement blocker. It must remain possible to
        // record the requirement before a resource is provisioned.
        if case
            .labels
            .keys()
            .chain(case.claims.keys())
            .any(|k| !valid_key(k))
        {
            return Err(format!("Invalid label or claim key in case '{}'", case.key));
        }
        if case.claims.values().any(|v| *v == 0) {
            return Err(format!(
                "Case '{}' needs positive claim quantities",
                case.key
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Host, Resource, TestCase};

    fn inventory() -> Definition {
        let host = |key: &str| Host {
            key: key.into(),
            test: true,
            ..Default::default()
        };
        Definition {
            hosts: vec![host("one"), host("two")],
            resources: vec![Resource {
                key: "pool".into(),
                hosts: vec!["one".into(), "two".into()],
                ..Default::default()
            }],
            cases: vec![TestCase {
                key: "demo".into(),
                claims: [("unprovisioned".into(), 1)].into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn allow_staged_requirements_and_reject_broken_references() {
        let mut d = inventory();
        check(&d).unwrap();
        d.resources[0].hosts[1] = "one".into();
        assert!(check(&d).unwrap_err().contains("Duplicate host"));
        d.resources[0].hosts.clear();
        check(&d).unwrap();
        d.cases[0].hosts = vec!["unknown".into()];
        assert!(check(&d).unwrap_err().contains("Unknown host"));
        d.cases[0].hosts.clear();
        d.cases[0].claims.insert("pool".into(), 0);
        assert!(check(&d).unwrap_err().contains("positive"));
    }

    #[test]
    fn bound_hosts_must_be_distinct_even_when_disabled() {
        let mut d = inventory();
        d.hosts[0].disabled = true;
        d.hosts[0].binding = "worker".into();
        d.hosts[1].binding = "worker".into();
        assert!(check(&d).unwrap_err().contains("reuses"));
        d.hosts[1].binding = "different".into();
        check(&d).unwrap();
        d.hosts[1].test = false;
        assert!(check(&d).unwrap_err().contains("role"));
    }
}
