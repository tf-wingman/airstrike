//! Compare operator-owned worker capabilities against Target declarations.
use airstrike_model::{Binding, Host};

/// Check one worker projection, both during planning and before dispatch.
/// The server must verify Target grants and physical enrollment separately.
/// Remote workers may supply platform details only during their live probe.
pub fn check_binding(host: &Host, binding: &Binding) -> Result<(), String> {
    if host.disabled || !binding.enabled || host.binding.is_empty() || host.binding != binding.key {
        return Err("Host is disabled or has no matching worker binding".into());
    }
    let compatible = |expected: &str, declared: &str| {
        expected.is_empty() || declared.is_empty() || expected == declared
    };
    if host.transport != binding.transport
        || !compatible(&host.platform, &binding.platform)
        || !compatible(&host.architecture, &binding.architecture)
    {
        return Err("Worker no longer matches the accepted Host".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Transport;

    #[test]
    fn remote_compatibility_defers_only_missing_probe_details() {
        let host = Host {
            binding: "worker".into(),
            platform: "linux".into(),
            architecture: "aarch64".into(),
            transport: Transport::Ssh,
            ..Default::default()
        };
        let mut binding = Binding {
            key: host.binding.clone(),
            transport: Transport::Ssh,
            enabled: true,
            ..Default::default()
        };
        assert!(check_binding(&host, &binding).is_ok());
        binding.architecture = "x86_64".into();
        assert!(check_binding(&host, &binding).is_err());
        binding.architecture.clone_from(&host.architecture);
        binding.platform = "windows".into();
        assert!(check_binding(&host, &binding).is_err());
        binding.platform.clone_from(&host.platform);
        assert!(check_binding(&host, &binding).is_ok());
        binding.transport = Transport::Local;
        assert!(check_binding(&host, &binding).is_err());
        binding.transport = Transport::Ssh;
        binding.enabled = false;
        assert!(check_binding(&host, &binding).is_err());
        binding.enabled = true;
        binding.key = "other".into();
        assert!(check_binding(&host, &binding).is_err());
    }
}
