//! Agents can request a run using existing Host bindings. They see the
//! permitted operations of enrolled Hosts, never Worker profiles or SSH keys.

use std::{collections::BTreeMap, sync::Arc};

use airstrike_model::{Binding, TargetDetail};
use uuid::Uuid;

use super::Agents;
use crate::dispatcher::check_host;

impl Agents {
    pub fn with_bindings(
        mut self,
        bindings: Arc<BTreeMap<String, Binding>>,
        grants: Arc<BTreeMap<String, Uuid>>,
    ) -> Self {
        self.bindings = bindings;
        self.grants = grants;
        self
    }

    pub(super) fn capabilities<'a>(
        &'a self,
        detail: &'a TargetDetail,
    ) -> Result<BTreeMap<&'a str, &'a Binding>, String> {
        detail
            .definition
            .hosts
            .iter()
            .filter(|h| !h.disabled && !h.binding.is_empty())
            .map(|host| {
                let binding = self
                    .bindings
                    .get(&host.binding)
                    .ok_or("Host binding is no longer configured.")?;
                check_host(detail.target.id, host, binding, &self.grants)?;
                Ok((host.key.as_str(), binding))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Host;

    #[test]
    fn only_enrolled_available_target_commands_enter_the_chat_context() {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        let key = "build".to_owned();
        let binding = Binding {
            key: key.clone(),
            enabled: true,
            commands: vec!["smoke".into()],
            ..Default::default()
        };
        let service = Agents::new(Default::default(), Default::default()).with_bindings(
            Arc::new(BTreeMap::from([(key.clone(), binding)])),
            Arc::new(BTreeMap::from([(key.clone(), detail.target.id)])),
        );
        assert!(service.capabilities(&detail).unwrap().is_empty());
        detail.definition.hosts.push(Host {
            key: "primary".into(),
            binding: key,
            ..Default::default()
        });
        assert_eq!(
            service.capabilities(&detail).unwrap()["primary"].commands,
            ["smoke"]
        );
        detail.target.id = Uuid::now_v7();
        assert!(service.capabilities(&detail).is_err());
        detail.definition.hosts[0].disabled = true;
        assert!(service.capabilities(&detail).unwrap().is_empty());
    }
}
