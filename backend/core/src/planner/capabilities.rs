//! Compare operator-owned worker capabilities against Target declarations.
use super::{active_steps, parameters::expand_url};
use crate::validation::endpoint;
use airstrike_model::{Assignment, Binding, Host, Task, TestCase};
use std::collections::{BTreeMap, BTreeSet};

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

/// Index one grant snapshot. A missing entry is different from compiling
/// without the operator's inventory at all.
#[derive(Default)]
pub(super) struct Grants<'a>(Option<BTreeMap<&'a str, Grant<'a>>>);

struct Grant<'a> {
    binding: &'a Binding,
    commands: BTreeSet<&'a str>,
    origins: BTreeSet<String>,
}

fn granted_origin(raw: &str) -> Option<String> {
    let authority = raw.split_once("://")?.1;
    if authority
        .strip_suffix('/')
        .unwrap_or(authority)
        .contains(['/', '?', '#'])
    {
        return None;
    }
    Some(endpoint(raw).ok()?.origin().ascii_serialization())
}

impl<'a> Grants<'a> {
    pub fn new(bindings: &'a [Binding]) -> Result<Self, String> {
        let mut grants = BTreeMap::new();
        for binding in bindings {
            let grant = Grant {
                binding,
                commands: binding.commands.iter().map(String::as_str).collect(),
                origins: binding
                    .origins
                    .iter()
                    .filter_map(|s| granted_origin(s))
                    .collect(),
            };
            if grants.insert(binding.key.as_str(), grant).is_some() {
                return Err("Duplicate worker binding in operator grants".into());
            }
        }
        Ok(Self(Some(grants)))
    }

    pub fn check(&self, host: &Host, needs: &[Need<'_>]) -> Result<(), String> {
        let Some(grants) = &self.0 else { return Ok(()) };
        let grant = grants
            .get(host.binding.as_str())
            .ok_or("has no available worker grant")?;
        check_binding(host, grant.binding)?;
        for need in needs {
            match need {
                Need::Command(kind, name) if !grant.commands.contains(name) => {
                    return Err(format!("lacks {kind} command '{name}'"));
                }
                Need::Browser if !grant.binding.browser => {
                    return Err("has no browser grant".into());
                }
                Need::Sandbox if !grant.binding.sandbox => {
                    return Err("has no script sandbox".into());
                }
                Need::Origin(origin) if !grant.origins.contains(origin) => {
                    return Err(format!("has no grant for origin {origin}"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn test_needs<'t>(
        &self,
        case: &'t TestCase,
        job: &Assignment,
    ) -> Result<Vec<Need<'t>>, String> {
        let mut needs = Vec::new();
        if self.0.is_none() {
            return Ok(needs);
        }
        if !case.fixture.is_empty() {
            needs.push(Need::Command("fixture", &case.fixture));
        }
        for i in active_steps(job, case) {
            let task = &case.steps[i].task;
            match task {
                Task::Command { command } => needs.push(Need::Command("test", command)),
                Task::CommandMap { routes } => {
                    let command =
                        super::parameters::command_for(routes, &job.config).map_err(|e| {
                            format!("{e} at step '{}' in case '{}'", case.steps[i].key, case.key)
                        })?;
                    needs.push(Need::Command("test", command));
                }
                Task::Script { .. } => needs.push(Need::Sandbox),
                Task::Http { url, .. } | Task::Browser { url, .. } => {
                    let mut initial = url.clone();
                    expand_url(&mut initial, &job.config)?;
                    let initial = endpoint(&initial)?;
                    if let Task::Browser { steps, .. } = task {
                        needs.push(Need::Browser);
                        // The browser validates every declared navigation against
                        // the initial URL before opening the page. It rechecks
                        // the actual destination at runtime.
                        for op in steps.iter().filter(|s| s["op"] == "goto") {
                            let raw = op["url"].as_str().ok_or("Missing browser destination")?;
                            let url = initial
                                .join(raw)
                                .map_err(|_| "Invalid browser destination")?;
                            needs.push(Need::Origin(url.origin().ascii_serialization()));
                        }
                    }
                    needs.push(Need::Origin(initial.origin().ascii_serialization()));
                }
                Task::Agent { .. } | Task::Echo { .. } => {}
            }
        }
        // Multiple navigations often share an origin. Check each distinct
        // capability once per candidate Host, retaining the first blocker.
        if needs.len() > 1 {
            let mut seen = BTreeSet::new();
            needs.retain(|need| seen.insert(need.clone()));
        }
        Ok(needs)
    }
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Need<'a> {
    Command(&'static str, &'a str),
    Browser,
    Sandbox,
    Origin(String),
}

#[cfg(test)]
mod placement;

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Transport;

    #[test]
    fn repeated_navigations_share_one_origin_requirement() {
        let case = TestCase {
            steps: vec![airstrike_model::Step {
                task: Task::Browser {
                    url: "https://example.org".into(),
                    steps: vec![serde_json::json!({"op":"goto","url":"/home"}); 256],
                    screenshot: false,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let needs = Grants::new(&[])
            .unwrap()
            .test_needs(&case, &Assignment::default())
            .unwrap();
        assert!(
            matches!(needs.as_slice(), [Need::Browser, Need::Origin(origin)] if origin == "https://example.org")
        );
    }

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
