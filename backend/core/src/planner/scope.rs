use super::hosts;
use crate::validation;
use airstrike_model::{ConfigurationSlice, Coverage, Definition, Filters, Labels, LaunchScope};
use std::collections::BTreeSet;

/// Resolved selectors. An empty set here means that the intersection is empty.
pub struct Selection<'a> {
    pub matrix: Option<&'a str>,
    pub cases: BTreeSet<&'a str>,
    pub behaviors: BTreeSet<&'a str>,
    pub when: Filters,
    host_only: BTreeSet<&'a str>,
    pub policy: Coverage,
    pub slice: Option<ConfigurationSlice>,
    pub cases_restricted: bool,
}

impl Selection<'_> {
    pub(super) fn permits_axes(&self, dimensions: &[String]) -> bool {
        self.when
            .keys()
            .all(|key| dimensions.contains(key) || self.host_only.contains(key.as_str()))
    }

    pub fn filters_columns(&self, def: &Definition) -> bool {
        self.cases_restricted || self.behaviors.len() < def.behaviors.len()
    }

    pub fn can_narrow(&self, def: &Definition) -> bool {
        if !def.matrices.is_empty() {
            return !self.when.is_empty() || self.filters_columns(def);
        }
        def.dimensions.iter().any(|d| {
            self.when
                .get(&d.key)
                .is_some_and(|v| v.len() < d.values.len())
        })
    }

    /// Explicit selectors require the dimension to be present. A Host pin
    /// limits placement for every job, but can only narrow rows on axes
    /// that the matrix actually declares.
    pub fn matches(&self, config: &Labels) -> bool {
        self.when.iter().all(|(key, values)| match config.get(key) {
            Some(value) => values.contains(value),
            None => self.host_only.contains(key.as_str()),
        })
    }
}

/// Resolve references only in this Target. A Host narrows dimensions with
/// matching semantics and later constrains placement of every primary job.
pub fn resolve_scope<'a>(
    def: &'a Definition,
    scope: &LaunchScope,
) -> Result<Selection<'a>, String> {
    validation::validate_filters(&def.dimensions, &scope.when)?;
    let matrix = scope
        .matrix
        .as_deref()
        .map(|key| {
            def.matrices
                .iter()
                .find(|m| m.key == key)
                .map(|m| m.key.as_str())
                .ok_or("Unknown launch matrix")
        })
        .transpose()?;
    let host = if scope.host.is_empty() {
        None
    } else {
        Some(
            def.hosts
                .iter()
                .find(|h| h.key == scope.host)
                .ok_or("Unknown launch Host")?,
        )
    };
    let campaign = if scope.campaign.is_empty() {
        None
    } else {
        let campaign = def
            .campaigns
            .iter()
            .find(|c| c.key == scope.campaign)
            .ok_or("Unknown Campaign")?;
        if campaign.retired {
            return Err("Cannot launch a retired Campaign".into());
        }
        Some(campaign)
    };
    let mut when = Filters::new();
    let mut host_only = BTreeSet::new();
    for dim in &def.dimensions {
        let declared = campaign.and_then(|c| c.when.get(&dim.key));
        let requested = scope.when.get(&dim.key);
        let pinned = host
            .and_then(|h| hosts::attribute(h, &dim.key))
            .filter(|v| !v.is_empty());
        if pinned.is_some() && declared.is_none() && requested.is_none() {
            host_only.insert(dim.key.as_str());
        }
        if declared.is_some() || requested.is_some() || pinned.is_some() {
            let values = dim
                .values
                .iter()
                .filter(|v| declared.is_none_or(|set| set.contains(v)))
                .filter(|v| requested.is_none_or(|set| set.contains(v)))
                .filter(|v| pinned.is_none_or(|value| value == *v))
                .cloned()
                .collect();
            when.insert(dim.key.clone(), values);
        }
    }
    let policy = scope
        .policy
        .or_else(|| campaign.map(|c| c.policy))
        .unwrap_or_default();
    if scope.slice.is_some() && policy == Coverage::Pairwise {
        return Err("Pairwise selection needs the whole grid. Remove the slice or select a different coverage policy".into());
    }
    Ok(Selection {
        matrix,
        policy,
        slice: scope.slice.clone(),
        when,
        host_only,
        cases_restricted: !scope.cases.is_empty() || campaign.is_some_and(|c| !c.cases.is_empty()),
        cases: members(
            def.cases.iter().map(|c| c.key.as_str()),
            &scope.cases,
            campaign.map(|c| c.cases.as_slice()),
            "case",
        )?,
        behaviors: members(
            def.behaviors.iter().map(|b| b.key.as_str()),
            &scope.behaviors,
            campaign.map(|c| c.behaviors.as_slice()),
            "expected behavior",
        )?,
    })
}

fn members<'a>(
    known: impl Iterator<Item = &'a str>,
    requested: &[String],
    campaign: Option<&[String]>,
    kind: &str,
) -> Result<BTreeSet<&'a str>, String> {
    let mut selected: BTreeSet<_> = known.collect();
    if !requested.is_empty() {
        let keys: BTreeSet<_> = requested.iter().map(String::as_str).collect();
        if keys.len() != requested.len() || !keys.is_subset(&selected) {
            return Err(format!("Unknown or repeated {kind} in launch scope"));
        }
        selected.retain(|k| keys.contains(k));
    }
    if let Some(saved) = campaign.filter(|keys| !keys.is_empty()) {
        let keys: BTreeSet<_> = saved.iter().map(String::as_str).collect();
        selected.retain(|k| keys.contains(k));
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Campaign, Dimension, Host, TestCase};

    #[test]
    fn only_a_host_pin_can_match_a_row_without_its_dimension() {
        let def: Definition = serde_json::from_value(serde_json::json!({
            "dimensions":[{"key":"platform","values":["linux","macos"]}],
            "hosts":[{"key":"builder","platform":"linux"}],
            "campaigns":[{"key":"linux","when":{"platform":["linux"]}}]
        }))
        .unwrap();
        let mut scope = LaunchScope {
            host: "builder".into(),
            ..Default::default()
        };
        let selected = resolve_scope(&def, &scope).unwrap();
        assert!(selected.matches(&Labels::new()));
        assert!(!selected.matches(&[("platform".into(), "macos".into())].into()));
        scope.campaign = "linux".into();
        assert!(!resolve_scope(&def, &scope).unwrap().matches(&Labels::new()));
        scope.campaign.clear();
        scope.when.insert("platform".into(), vec!["linux".into()]);
        assert!(!resolve_scope(&def, &scope).unwrap().matches(&Labels::new()));
    }

    #[test]
    fn never_broaden_an_empty_intersection() {
        let def = Definition {
            dimensions: vec![Dimension {
                key: "platform".into(),
                values: vec!["a".into(), "b".into()],
                ..Default::default()
            }],
            hosts: vec![Host {
                key: "local".into(),
                platform: "a".into(),
                ..Default::default()
            }],
            cases: ["a", "b"]
                .map(|key| TestCase {
                    key: key.into(),
                    ..Default::default()
                })
                .into(),
            campaigns: vec![Campaign {
                key: "smoke".into(),
                cases: vec!["a".into()],
                policy: Coverage::Boundary,
                when: [("platform".into(), vec!["b".into()])].into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut scope = LaunchScope {
            host: "local".into(),
            campaign: "smoke".into(),
            cases: vec!["b".into()],
            ..Default::default()
        };
        let selected = resolve_scope(&def, &scope).unwrap();
        assert_eq!(selected.policy, Coverage::Boundary);
        assert!(selected.cases.is_empty());
        assert!(selected.when["platform"].is_empty());
        scope.host = "foreign".into();
        assert!(resolve_scope(&def, &scope).is_err());
    }
}
