use super::{Configurations, Selection, limits::Budget};
use airstrike_model::{
    Behavior, ConfigurationRange, Definition, Disposition, Expectation, Filters, Labels,
    Obligation, digest,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn matches(filters: &Filters, config: &Labels) -> bool {
    filters
        .iter()
        .all(|(dim, values)| config.get(dim).is_some_and(|v| values.contains(v)))
}

/// Expected coverage before any case or Host is chosen. Each configuration
/// has one slot per behavior and one gap per action with no declared behavior.
#[derive(Default)]
pub struct Matrix {
    pub obligations: Vec<Obligation>,
    pub width: usize,
    pub narrowed: bool,
    pub truncated: bool,
    pub range: Option<ConfigurationRange>,
}

impl Matrix {
    pub fn declarations(def: &Definition, selection: &Selection) -> Result<Self, String> {
        Self::from_dimensions(def, selection, &def.dimensions)
    }

    pub(super) fn from_dimensions(
        def: &Definition,
        selection: &Selection,
        dimensions: &[airstrike_model::Dimension],
    ) -> Result<Self, String> {
        let actions: BTreeMap<_, _> = def.actions.iter().map(|a| (&a.key, digest(a))).collect();
        let mut bound = BTreeSet::new();
        let mut columns = Vec::new();
        for behavior in &def.behaviors {
            let action = &behavior.action;
            let revision = actions.get(action).ok_or("Unknown action for behavior")?;
            bound.insert(action);
            columns.push((action, Some(behavior), digest(&(revision, behavior))));
        }
        for (action, revision) in actions {
            if !bound.contains(action) {
                columns.push((action, None, revision));
            }
        }
        if columns.is_empty() {
            if selection.slice.is_some() {
                return Err("Declare an action before slicing the matrix".into());
            }
            return Ok(Self::default());
        }

        let (rows, range) = if let Some(request) = &selection.slice {
            let (rows, range) =
                Configurations::slice(dimensions, &selection.when, columns.len(), request)?;
            (rows, Some(range))
        } else {
            (
                Configurations::new(dimensions, &selection.when, columns.len()),
                None,
            )
        };
        let mut result = Self {
            range,
            width: columns.len(),
            narrowed: rows.narrowed,
            truncated: rows.truncated,
            ..Self::default()
        };
        let mut budget = Budget::new();
        budget.account(def)?;
        'rows: for config in rows {
            let row = digest(&config);
            let start = result.obligations.len();
            let excluded = def
                .exclusions
                .iter()
                .filter(|rule| matches(&rule.when, &config))
                .max_by_key(|rule| rule.invalid);
            let in_scope = matches(&selection.when, &config);
            for &(action, rule, ref revision) in &columns {
                let behavior = rule.map(|b| b.key.as_str()).unwrap_or_default();
                let key = digest(&("obligation", action, behavior, &row));
                let (disposition, reason) = classify(rule, &config, selection, in_scope, excluded);
                let entry = Obligation {
                    digest: digest(&(&key, revision)),
                    key,
                    action: action.clone(),
                    behavior: behavior.into(),
                    config: config.clone(),
                    disposition,
                    reason,
                    checks: Vec::new(),
                };
                if budget.account(&entry).is_err() {
                    result.obligations.truncate(start);
                    result.truncated = true;
                    break 'rows;
                }
                result.obligations.push(entry);
            }
        }
        Ok(result)
    }
}

fn classify(
    rule: Option<&Behavior>,
    config: &Labels,
    selection: &Selection,
    in_scope: bool,
    excluded: Option<&airstrike_model::Exclusion>,
) -> (Disposition, String) {
    use Disposition::*;
    if let Some(e) = excluded.filter(|e| e.invalid) {
        return (Invalid, format!("{} — {}", e.key, e.reason));
    }
    let Some(rule) = rule else {
        return (Unspecified, "No behavior declared for this action".into());
    };
    if !matches(&rule.when, config) || rule.expectation == Expectation::NotApplicable {
        return (
            NotApplicable,
            "Behavior does not apply to this configuration".into(),
        );
    }
    if rule.expectation == Expectation::Unspecified {
        return (Unspecified, "No expectation declared".into());
    }
    if let Some(e) = excluded {
        return (Excluded, format!("{} — {}", e.key, e.reason));
    }
    if !in_scope || !selection.behaviors.contains(rule.key.as_str()) {
        return (Unselected, "Outside the launch scope".into());
    }
    // The binding phase must attach every required check before selecting it.
    (Missing, "No enabled case implements this behavior".into())
}

#[cfg(test)]
mod tests {
    use super::super::resolve_scope;
    use super::*;
    use airstrike_model::{Action, Dimension, Exclusion};

    #[test]
    fn exclusions_gaps_and_implementations_are_separate_planning_facts() {
        let def = Definition {
            dimensions: vec![Dimension {
                key: "d".into(),
                values: ["a", "b", "c", "d"].map(String::from).into(),
                ..Default::default()
            }],
            actions: ["write", "export"]
                .map(|key| Action {
                    key: key.into(),
                    ..Default::default()
                })
                .into(),
            behaviors: vec![Behavior {
                key: "saved".into(),
                action: "write".into(),
                when: [("d".into(), vec!["a".into(), "b".into(), "c".into()])].into(),
                ..Default::default()
            }],
            exclusions: ["b", "c"]
                .map(|value| Exclusion {
                    key: value.into(),
                    invalid: value == "b",
                    when: [("d".into(), vec![value.into()])].into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let selection = resolve_scope(&def, &Default::default()).unwrap();
        let matrix = Matrix::declarations(&def, &selection).unwrap();
        use Disposition::*;
        assert_eq!(matrix.width, 2);
        assert_eq!(
            matrix
                .obligations
                .iter()
                .map(|o| o.disposition)
                .collect::<Vec<_>>(),
            [
                Missing,
                Unspecified,
                Invalid,
                Invalid,
                Excluded,
                Unspecified,
                NotApplicable,
                Unspecified
            ]
        );
    }
}
