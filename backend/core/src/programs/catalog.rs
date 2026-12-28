use airstrike_model::{AgentRole, Catalog, ProgramRole, digest};
use serde::Deserialize;
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: String,
    name: String,
    description: String,
    caller: String,
    ownership: String,
    kind: String,
    #[serde(default)]
    content: Value,
}

impl Entry {
    fn release(self) -> ProgramRole {
        let mut role = ProgramRole {
            key: self.key,
            name: self.name,
            description: self.description,
            caller: self.caller,
            ownership: self.ownership,
            kind: self.kind,
            content: match self.content {
                Value::Null => String::new(),
                Value::String(s) => s,
                mut data => {
                    data.sort_all_objects();
                    serde_json::to_string_pretty(&data).expect("JSON defaults")
                }
            },
            digest: String::new(),
        };
        role.digest = digest(&("airstrike.role.v1", env!("CARGO_PKG_VERSION"), &role));
        role
    }
}

static RELEASE: LazyLock<Catalog> = LazyLock::new(|| {
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("../../../../defaults/programs.json"))
            .expect("validated release manifest");
    Catalog {
        roles: entries.into_iter().map(Entry::release).collect(),
    }
});

/// Return a detached copy so no Target can mutate the release.
pub fn catalog() -> Catalog {
    RELEASE.clone()
}

/// Include this release identity when compiling a frozen plan.
pub fn catalog_digest() -> String {
    static HASH: LazyLock<String> = LazyLock::new(|| digest(&*RELEASE));
    HASH.clone()
}

/// Immutable starter text. The provider controller separately enforces grants.
pub fn starter_instructions(role: AgentRole) -> &'static str {
    let key = role.to_string();
    RELEASE
        .roles
        .iter()
        .find(|entry| entry.kind == "agent" && entry.key == key)
        .expect("every agent role has a released starter")
        .content
        .as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_agent_roles_have_starters() {
        let roles = catalog().roles;
        assert_eq!(roles.len(), 28);
        assert_eq!(
            roles
                .iter()
                .filter(|role| role.ownership == "agent")
                .count(),
            AgentRole::ALL.len()
        );
        for role in AgentRole::ALL {
            assert!(!starter_instructions(*role).is_empty());
        }
    }

    #[test]
    fn deterministic_roles_have_only_the_documented_extension_points() {
        let mut copy = catalog();
        let mut keys = HashSet::new();
        for role in &copy.roles {
            assert!(keys.insert(&role.key));
            assert!(!role.description.is_empty());
            assert_eq!(role.digest.len(), 64);
        }
        let by_class = |class: &str| copy.roles.iter().filter(|r| r.ownership == class).count();
        assert_eq!(by_class("core"), 13);
        assert_eq!(by_class("default"), 3);
        assert_eq!(by_class("target"), 2);
        for role in copy.roles.iter().filter(|r| r.ownership != "agent") {
            match role.kind.as_str() {
                "core" | "script" => assert!(role.content.is_empty()),
                "collector" | "parser" | "renderer" | "recovery" => {
                    assert!(
                        serde_json::from_str::<Value>(&role.content)
                            .unwrap()
                            .is_object()
                    );
                }
                kind => panic!("unknown deterministic role {kind}"),
            }
        }
        copy.roles.clear();
        assert_ne!(digest(&copy), catalog_digest());
        assert_eq!(digest(&catalog()), catalog_digest());
    }
}
