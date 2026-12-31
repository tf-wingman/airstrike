//! Scope proposals use product evidence. Rust resolves overlap and assigns the budget.

mod stage;
pub use stage::scope;
pub mod proposal;
mod selection;
pub use selection::select;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const SCOPE_PATH: &str = "scope/plan.json";

/// Frozen inputs and decisions for the case designer and the release report.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub schema_version: u32,
    pub source_revision: String,
    /// Declared deployments and contracts have no source commit of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs_sha256: Option<String>,
    pub test_revision: String,
    pub catalog_version: u32,
    pub budget: Budget,
    pub obligations: Vec<Obligation>,
    pub selected: Vec<String>,
    pub required_obligations: Vec<String>,
    pub gaps: Vec<String>,
}

/// Use the same ordered list for scope and execution. Do not write private
/// workstation locations to a shared plan just to identify the deployment.
pub fn inputs_digest(inputs: &serde_json::Value) -> Option<String> {
    if inputs.is_null() || inputs.as_array().is_some_and(Vec::is_empty) {
        return None;
    }
    Some(format!(
        "{:x}",
        Sha256::digest(inputs.to_string().as_bytes())
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Budget {
    pub max_cases: usize,
    pub runner_secs: u64,
    pub estimated_secs: u64,
    pub unpriced: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Obligation {
    pub id: String,
    pub operation_id: String,
    /// Input provenance for reusing the complete previous proposal on a later plan.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub facts_key: String,
    pub surface_ids: Vec<String>,
    pub suite: String,
    pub actor: String,
    pub variant: String,
    pub initial_state: String,
    pub event: String,
    pub observation: String,
    pub expected: String,
    pub prohibited: String,
    pub risk: String,
    pub boundary: String,
    pub method: String,
    pub implementation: String,
    pub observations: Vec<String>,
    pub purpose: String,
    pub evidence: Vec<String>,
    pub existing_tests: Vec<String>,
    pub decision: String,
    pub required: bool,
    pub consequence: u8,
    pub direct_impact: bool,
    /// Estimated runner seconds for the whole family, including setup and cleanup.
    pub estimate_secs: Option<u64>,
    pub reason: String,
    pub activate_when: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repair_reference: String,
    pub selected: bool,
    pub selection_reason: String,
}

fn key(fields: &[&str]) -> String {
    let mut hash = Sha256::new();
    for field in fields {
        let value = field.trim();
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    format!("{:x}", hash.finalize())[..32].to_string()
}

impl Obligation {
    /// Ask the catalog whether this implementation can expose every requested fact.
    pub fn supported(&self) -> bool {
        let facts: Vec<_> = self.observations.iter().map(String::as_str).collect();
        !facts.is_empty()
            && airstrike_methods::implementations_for(&self.method, &facts)
                .is_ok_and(|ids| ids.contains(&self.implementation.as_str()))
    }

    /// An expected result is a claim about this observation, never its identity.
    pub fn identity(&self) -> String {
        format!(
            "obl_{}",
            key(&[
                &self.operation_id,
                &self.actor,
                &self.variant,
                &self.initial_state,
                &self.event,
                &self.observation,
            ])
        )
    }

    /// Variants and observations can share a procedure and its setup costs.
    pub fn family_key(&self) -> String {
        key(&[
            &self.operation_id,
            &self.suite,
            &self.event,
            &self.method,
            &self.implementation,
            &self.boundary,
        ])
    }
}

fn unique(mut items: Vec<String>) -> Vec<String> {
    items.sort();
    items.dedup();
    items
}

/// Reduce identical claims without discarding the sources of disagreements.
pub fn reconcile(mut proposals: Vec<Obligation>) -> Vec<Obligation> {
    for item in &mut proposals {
        item.id = item.identity();
        item.selected = false;
        item.selection_reason.clear();
    }
    // For equivalent claims prefer a capable implementation and a priced, cheaper family.
    proposals.sort();
    proposals.sort_by_cached_key(|p| (!p.supported(), p.estimate_secs.unwrap_or(u64::MAX)));
    let mut table = BTreeMap::<String, Obligation>::new();
    for item in proposals {
        let Some(row) = table.get_mut(&item.id) else {
            table.insert(item.id.clone(), item);
            continue;
        };
        let disagreement = row.expected != item.expected
            || row.prohibited != item.prohibited
            || row.decision != item.decision;
        row.required |= item.required;
        row.direct_impact |= item.direct_impact;
        row.consequence = row.consequence.max(item.consequence);
        row.surface_ids.extend(item.surface_ids);
        row.existing_tests.extend(item.existing_tests);
        row.evidence.extend(item.evidence);
        if disagreement {
            row.reason = format!(
                "Conflicting scope or effects. {} / {}. Alternative: {}. Expected {:?}. Prohibited {:?}.",
                row.reason, item.reason, item.decision, item.expected, item.prohibited
            );
            row.decision = "needs_decision".into();
            row.activate_when = "Resolve conflicting evidence for this observation.".into();
        }
    }
    table
        .into_values()
        .map(|mut row| {
            row.evidence = unique(row.evidence);
            row.surface_ids = unique(row.surface_ids);
            row.existing_tests = unique(row.existing_tests);
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deployment_identity_changes_with_the_declared_build_or_location() {
        let original =
            serde_json::json!([{"kind":"application","location":"lab","description":"Build A"}]);
        let key = inputs_digest(&original);
        assert_eq!(key.as_deref().map(str::len), Some(64));
        assert_eq!(key, inputs_digest(&original.clone()));
        for field in ["description", "location"] {
            let mut changed = original.clone();
            changed[0][field] = "new".into();
            assert_ne!(key, inputs_digest(&changed));
        }
        assert_eq!(inputs_digest(&serde_json::json!([])), None);
    }

    #[test]
    fn prefer_a_supported_observer_to_a_cheaper_incomplete_check() {
        let a = Obligation {
            method: "example".into(),
            implementation: "browser".into(),
            observations: vec!["saved".into()],
            estimate_secs: Some(1),
            ..Default::default()
        };
        let mut b = a.clone();
        b.implementation = "service".into();
        b.estimate_secs = Some(2);
        let mut c = b.clone();
        c.estimate_secs = Some(3);
        let rows = reconcile(vec![a, b, c]);
        assert_eq!(rows[0].implementation, "service");
        assert_eq!(rows[0].estimate_secs, Some(2));
    }

    #[test]
    fn identity_preserves_variants_and_observation_times() {
        let a = Obligation {
            operation_id: "save".into(),
            variant: "accepted".into(),
            observation: "before retry".into(),
            ..Default::default()
        };
        let mut b = a.clone();
        b.observation = "after retry".into();
        assert_ne!(a.identity(), b.identity());
        assert_eq!(a.family_key(), b.family_key());
        b = a.clone();
        b.variant = "refused".into();
        assert_ne!(a.identity(), b.identity());
        b.implementation = "worker".into();
        assert_ne!(a.family_key(), b.family_key());
    }

    #[test]
    fn preserve_one_conflict_with_every_source_and_original_priority() {
        let a = Obligation {
            expected: "3".into(),
            decision: "include".into(),
            evidence: vec!["a:2".into()],
            ..Default::default()
        };
        let mut b = a.clone();
        b.evidence = vec!["b:9".into()];
        b.required = true;
        let mut c = b.clone();
        c.prohibited = "writes".into();
        assert_eq!(a.identity(), c.identity());
        let rows = reconcile(vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(rows, reconcile(vec![c, b, a]));
        assert_eq!(rows.len(), 1);
        assert!(rows[0].required);
        assert_eq!(rows[0].evidence, ["a:2", "b:9"]);
        assert_eq!(rows[0].decision, "needs_decision");
        assert!(rows[0].reason.contains("writes"));
    }
}
