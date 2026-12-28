use airstrike_model::{Binding, Host};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Check the current operator grant and declared host before contacting a
/// worker. Callers must also check the durable physical enrollment in storage.
pub(crate) fn check_host(
    target_id: Uuid,
    host: &Host,
    binding: &Binding,
    grants: &BTreeMap<String, Uuid>,
) -> Result<(), String> {
    if host.disabled || !binding.enabled || host.binding.is_empty() || host.binding != binding.key {
        return Err("Host is disabled or has no matching worker binding".into());
    }
    if grants.get(&binding.key).is_some_and(|id| *id != target_id) {
        return Err("Worker is unavailable to this Target".into());
    }
    if host.transport != binding.transport
        || !compatible(&host.platform, &binding.platform)
        || !compatible(&host.architecture, &binding.architecture)
    {
        return Err("Worker no longer matches the accepted Host".into());
    }
    Ok(())
}

// A remote worker may only advertise platform details during its live probe.
fn compatible(expected: &str, declared: &str) -> bool {
    expected.is_empty() || declared.is_empty() || expected == declared
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Transport;

    #[test]
    fn operator_restrictions_and_current_capabilities_are_mandatory() {
        let target = Uuid::now_v7();
        let host = Host {
            binding: "worker".into(),
            platform: "linux".into(),
            ..Default::default()
        };
        let mut binding = Binding {
            key: "worker".into(),
            enabled: true,
            ..Default::default()
        };
        let mut grants = BTreeMap::new();
        assert!(check_host(target, &host, &binding, &grants).is_ok());
        grants.insert("worker".into(), target);
        assert!(check_host(Uuid::now_v7(), &host, &binding, &grants).is_err());
        binding.platform = "windows".into();
        assert!(check_host(target, &host, &binding, &grants).is_err());
        binding.platform = "linux".into();
        assert!(check_host(target, &host, &binding, &grants).is_ok());
        binding.transport = Transport::Ssh;
        assert!(check_host(target, &host, &binding, &grants).is_err());
        binding.transport = Transport::Local;
        binding.enabled = false;
        assert!(check_host(target, &host, &binding, &grants).is_err());
    }
}
