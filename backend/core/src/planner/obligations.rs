use super::{Configurations, MAX_OBLIGATIONS, Selection, limits::Budget};
use airstrike_model::{
    Behavior, CellExpectation, ConfigurationRange, Definition, Disposition, Expectation, Filters,
    Labels, Obligation, digest,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn matches(filters: &Filters, config: &Labels) -> bool {
    filters
        .iter()
        .all(|(dim, values)| config.get(dim).is_some_and(|v| values.contains(v)))
}

/// Expected coverage before any case or Host is chosen. All obligations for
/// the same configuration are adjacent, even when rows differ in length.
#[derive(Default)]
pub struct Matrix {
    pub obligations: Vec<Obligation>,
    pub narrowed: bool,
    pub truncated: bool,
    pub range: Option<ConfigurationRange>,
}

pub(super) struct Column<'a> {
    pub action: &'a str,
    pub behavior: Option<&'a Behavior>,
    revision: String,
}

impl<'a> Column<'a> {
    pub fn action(action: &'a airstrike_model::Action) -> Self {
        Self {
            action: &action.key,
            behavior: None,
            revision: digest(action),
        }
    }

    pub fn with_behavior(&self, behavior: &'a Behavior) -> Self {
        Self {
            action: self.action,
            behavior: Some(behavior),
            revision: digest(&(&self.revision, behavior)),
        }
    }
}

impl Matrix {
    pub fn declarations(def: &Definition, selection: &Selection) -> Result<Self, String> {
        if !def.matrices.is_empty() {
            return Self::named(def, selection, false);
        }
        Self::from_dimensions(def, selection, &def.dimensions)
    }

    pub fn narrow(def: &Definition, selection: &Selection) -> Result<Self, String> {
        if !def.matrices.is_empty() {
            return Self::named(def, selection, true);
        }
        let mut dimensions = def.dimensions.clone();
        for d in &mut dimensions {
            if let Some(values) = selection.when.get(&d.key) {
                d.values.clone_from(values);
            }
        }
        let mut slice = Self::from_dimensions(def, selection, &dimensions)?;
        slice.narrowed = true;
        Ok(slice)
    }

    fn from_dimensions(
        def: &Definition,
        selection: &Selection,
        dimensions: &[airstrike_model::Dimension],
    ) -> Result<Self, String> {
        let actions: BTreeMap<_, _> = def
            .actions
            .iter()
            .map(|a| (&a.key, Column::action(a)))
            .collect();
        let mut bound = BTreeSet::new();
        let mut columns = Vec::new();
        for behavior in &def.behaviors {
            let action = &behavior.action;
            let parent = actions
                .get(action)
                .ok_or("Unknown operation for expected behavior")?;
            bound.insert(action);
            columns.push(parent.with_behavior(behavior));
        }
        for (action, column) in actions {
            if !bound.contains(action) {
                columns.push(column);
            }
        }
        if columns.is_empty() {
            if selection.slice.is_some() {
                return Err("Declare an operation before slicing the matrix".into());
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
            narrowed: rows.narrowed,
            truncated: rows.truncated,
            ..Self::default()
        };
        let mut budget = Budget::new();
        budget.account(def)?;
        for config in rows {
            if !result.append_row(
                def,
                selection,
                &config,
                columns.iter().map(|c| (c, None)),
                &mut budget,
            ) {
                break;
            }
        }
        Ok(result)
    }

    /// Commit the row only if every obligation fits. Keep identical keys
    /// for the same promise regardless of its presentation in the editor.
    pub(super) fn append_row<'a>(
        &mut self,
        def: &Definition,
        selection: &Selection,
        config: &Labels,
        columns: impl IntoIterator<Item = (&'a Column<'a>, Option<&'a CellExpectation>)>,
        budget: &mut Budget,
    ) -> bool {
        let row = digest(config);
        let start = self.obligations.len();
        let excluded = def
            .exclusions
            .iter()
            .filter(|rule| matches(&rule.when, config))
            .max_by_key(|rule| rule.invalid);
        let in_scope = selection.matches(config);
        for (column, expected) in columns {
            let behavior = column.behavior.map(|b| b.key.as_str()).unwrap_or_default();
            let key = digest(&("obligation", column.action, behavior, &row));
            let (mut disposition, mut reason) =
                classify(column.behavior, config, selection, in_scope, excluded);
            if expected.is_some_and(|e| e.behaviors.is_empty())
                && disposition != Disposition::Invalid
            {
                // Never reuse the old matcher after a free-text correction.
                disposition = Disposition::Unspecified;
                reason = "Map this cell's expected behavior to an assertion".into();
            }
            let entry = Obligation {
                digest: match expected {
                    None => digest(&(&key, &column.revision)),
                    Some(e) => digest(&(&key, &column.revision, e)),
                },
                expected: expected
                    .map(|e| e.text.clone())
                    .filter(|text| !text.is_empty()),
                key,
                action: column.action.into(),
                behavior: behavior.into(),
                config: config.clone(),
                disposition,
                reason,
                checks: Vec::new(),
            };
            if self.obligations.len() == MAX_OBLIGATIONS || budget.account(&entry).is_err() {
                self.obligations.truncate(start);
                self.truncated = true;
                return false;
            }
            self.obligations.push(entry);
        }
        true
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
