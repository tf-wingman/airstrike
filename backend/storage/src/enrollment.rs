//! Host keys are Target-local aliases. Only operator-configured physical
//! identities participate in global dedication.

use crate::{Error, Result, Scope, Store, Tx};
use airstrike_model::{Access, Definition, digest};
use std::collections::{BTreeMap, BTreeSet};

type Dedications = BTreeMap<String, String>;

impl Store {
    /// Map each trusted binding key to its stable identity. Aliases for the
    /// same physical resource must use the same identity across server instances.
    pub fn with_bindings(mut self, bindings: BTreeMap<String, String>) -> Self {
        self.bindings = bindings.into();
        self
    }
}

fn resolve(bindings: &BTreeMap<String, String>, definition: &Definition) -> Result<Dedications> {
    let mut desired = Dedications::new();
    let mut identities = BTreeSet::new();
    for host in &definition.hosts {
        // Unbound Hosts are planning placeholders. Disabled, bound Hosts keep
        // their dedication until the owner explicitly removes the binding.
        if host.binding.is_empty() {
            continue;
        }
        let identity = bindings
            .get(&host.binding)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Invalid("Host binding is unavailable".into()))?;
        if !identities.insert(identity) {
            return Err(Error::Conflict(
                "Two Hosts refer to the same resource".into(),
            ));
        }
        if desired.insert(host.key.clone(), digest(identity)).is_some() {
            return Err(Error::Invalid("Host keys must be unique".into()));
        }
    }
    Ok(desired)
}

impl Scope {
    async fn active_bindings(&self, tx: &mut Tx) -> Result<Dedications> {
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT host_key, identity FROM enrollment.dedication
             WHERE target_id = $1 AND released_at IS NULL",
        )
        .bind(self.target)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Check configuration after restart and before sending work to a Host.
    pub async fn check_bindings(&self, definition: &Definition) -> Result<()> {
        let (mut tx, target) = self.read_as(Access::Operator).await?;
        if target.archived {
            return Err(Error::Conflict("Target is archived".into()));
        }
        self.ensure_bindings(&mut tx, definition).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn ensure_bindings(&self, tx: &mut Tx, definition: &Definition) -> Result<()> {
        if resolve(&self.store.bindings, definition)? != self.active_bindings(tx).await? {
            return Err(Error::Conflict(
                "Host bindings changed. Review the inventory.".into(),
            ));
        }
        Ok(())
    }

    /// Called only on owner-authorized inventory changes, after checking that
    /// no active work or quarantined job could still require the old bindings.
    pub(super) async fn enroll(
        &self,
        tx: &mut Tx,
        previous: Option<&Definition>,
        definition: &Definition,
    ) -> Result<()> {
        let desired = resolve(&self.store.bindings, definition)?;
        let active = self.active_bindings(tx).await?;
        if let Some(previous) = previous {
            // A server profile may now point at different hardware. Editing a
            // label, notes or another Host must never approve that reassignment.
            let old_keys: BTreeMap<_, _> = previous
                .hosts
                .iter()
                .map(|host| (host.key.as_str(), host.binding.as_str()))
                .collect();
            for host in &definition.hosts {
                if !host.binding.is_empty()
                    && old_keys.get(host.key.as_str()) == Some(&host.binding.as_str())
                    && active.get(&host.key) != desired.get(&host.key)
                {
                    return Err(Error::Conflict(
                        "Host identity changed. Clear or replace the affected binding.".into(),
                    ));
                }
            }
        }
        for (key, identity) in &active {
            if desired.get(key) != Some(identity) {
                sqlx::query(
                    "UPDATE enrollment.dedication SET released_at = clock_timestamp()
                     WHERE target_id = $1 AND host_key = $2 AND released_at IS NULL",
                )
                .bind(self.target)
                .bind(key)
                .execute(&mut **tx)
                .await?;
            }
        }
        // Acquire new identities in a stable order across competing Targets.
        let mut claims: Vec<_> = desired
            .iter()
            .filter(|(key, identity)| active.get(*key) != Some(*identity))
            .collect();
        claims.sort_unstable_by_key(|(_, identity)| *identity);
        for (key, identity) in claims {
            let inserted = sqlx::query(
                "INSERT INTO enrollment.dedication (target_id, host_key, identity)
                 VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(self.target)
            .bind(key)
            .bind(identity)
            .execute(&mut **tx)
            .await?;
            if inserted.rows_affected() != 1 {
                return Err(Error::Conflict("Host identity is already dedicated".into()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Host;

    #[test]
    fn unbound_hosts_need_no_dedication_but_disabled_hosts_keep_theirs() {
        let bindings =
            BTreeMap::from([("a".into(), "host-A".into()), ("b".into(), "host-A".into())]);
        let mut definition = Definition::default();
        definition.hosts.push(Host {
            key: "one".into(),
            ..Default::default()
        });
        assert!(resolve(&bindings, &definition).unwrap().is_empty());
        definition.hosts[0].disabled = true;
        definition.hosts[0].binding = "a".into();
        assert_eq!(resolve(&bindings, &definition).unwrap().len(), 1);
        definition.hosts.push(Host {
            key: "two".into(),
            binding: "b".into(),
            ..Default::default()
        });
        assert!(matches!(
            resolve(&bindings, &definition),
            Err(Error::Conflict(_))
        ));
        definition.hosts[1].binding = "unknown".into();
        assert!(matches!(
            resolve(&bindings, &definition),
            Err(Error::Invalid(_))
        ));
    }
}
