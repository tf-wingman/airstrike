//! Preserve explicit removals during automatic discovery. A manual edit may
//! restore a key, after which normal automatic maintenance can resume.

use crate::{Error, Result, Scope};
use airstrike_model::{Access, Definition};
use std::collections::BTreeMap;

// Return only keys from one snapshot. Named matrices live in the revision
// JSON, so project their keys here too. Older revisions omit that array.
const REMOVED: &str = "
    WITH keys(collection, key, revision) AS (
        SELECT 'hosts', key, revision FROM inventory.host WHERE target_id=$1
        UNION ALL SELECT 'resources', key, revision FROM inventory.resource WHERE target_id=$1
        UNION ALL SELECT 'dimensions', key, revision FROM specification.dimension WHERE target_id=$1
        UNION ALL
        SELECT 'matrices', m.key, r.revision
        FROM specification.revision AS r
        CROSS JOIN LATERAL jsonb_to_recordset(r.definition -> 'matrices') AS m(key text)
        WHERE r.target_id = $1
        UNION ALL SELECT 'actions', key, revision FROM specification.action WHERE target_id=$1
        UNION ALL SELECT 'behaviors', key, revision FROM specification.behavior WHERE target_id=$1
        UNION ALL SELECT 'cases', key, revision FROM specification.test_case WHERE target_id=$1
        UNION ALL SELECT 'campaigns', key, revision FROM planning.campaign WHERE target_id=$1
        UNION ALL SELECT 'programs', key, revision FROM program.definition WHERE target_id=$1
    )
    SELECT collection, key FROM keys GROUP BY collection, key HAVING max(revision) < $2";

impl Scope {
    /// Return keys present in a previous revision and absent from the head.
    /// Empty collections are omitted. Keys are sorted within each collection.
    pub async fn removed_keys(&self) -> Result<BTreeMap<String, Vec<String>>> {
        let (mut tx, target) = self.read_as(Access::Operator).await?;
        let mut removed = BTreeMap::<String, Vec<String>>::new();
        if target.revision > 1 {
            let rows = sqlx::query_as::<_, (String, String)>(REMOVED)
                .bind(self.target)
                .bind(target.revision)
                .fetch_all(&mut *tx)
                .await?;
            for (collection, key) in rows {
                removed.entry(collection).or_default().push(key);
            }
        }
        tx.commit().await?;
        for keys in removed.values_mut() {
            keys.sort_unstable();
        }
        Ok(removed)
    }

    /// Call for auto-authored changes before saving against their original
    /// revision. Optimistic concurrency protects against a subsequent removal.
    pub async fn prevent_reintroduction(&self, proposed: &Definition) -> Result<()> {
        let removed = self.removed_keys().await?;
        macro_rules! check {
            ($field:ident) => {
                if let Some(keys) = removed.get(stringify!($field))
                    && let Some(item) = proposed
                        .$field
                        .iter()
                        .find(|item| keys.binary_search(&item.key).is_ok())
                {
                    return Err(removed_key(stringify!($field), &item.key));
                }
            };
        }
        check!(hosts);
        check!(resources);
        check!(dimensions);
        check!(matrices);
        check!(actions);
        check!(behaviors);
        check!(cases);
        check!(campaigns);
        check!(programs);
        Ok(())
    }
}

fn removed_key(collection: &str, key: &str) -> Error {
    let label = if key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        format!(" '{key}'")
    } else {
        String::new()
    };
    Error::Conflict(format!(
        "Key{label} was removed from {collection}. Restore it manually before using it again."
    ))
}
