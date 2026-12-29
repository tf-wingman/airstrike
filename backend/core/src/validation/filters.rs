use std::collections::{BTreeMap, BTreeSet};

use airstrike_model::{Dimension, Filters};

use super::{limits, valid_key};

/// A launch selector is interpreted against exactly the same domains as a case.
pub fn validate_filters(dimensions: &[Dimension], filters: &Filters) -> Result<(), String> {
    Domains::new(dimensions)?.check(filters)
}

/// Build the index once for all filters in a definition.
pub(super) struct Domains<'a>(BTreeMap<&'a str, BTreeSet<&'a str>>);

impl<'a> Domains<'a> {
    pub(super) fn new(dimensions: &'a [Dimension]) -> Result<Self, String> {
        if dimensions.len() > limits::DIMENSIONS {
            return Err(format!(
                "A matrix can have at most {} dimensions",
                limits::DIMENSIONS
            ));
        }
        let mut domains = BTreeMap::new();
        for d in dimensions {
            if !valid_key(&d.key) {
                return Err("Invalid dimension key".into());
            }
            if !(1..=limits::DIMENSION_VALUES).contains(&d.values.len()) {
                return Err(format!(
                    "Dimension '{}' needs 1 to {} values",
                    d.key,
                    limits::DIMENSION_VALUES
                ));
            }
            let mut values = BTreeSet::new();
            for value in &d.values {
                if value.trim().is_empty()
                    || value.len() > 1024
                    || value.chars().any(char::is_control)
                {
                    return Err(format!(
                        "Dimension '{}' needs nonblank, single-line values of at most 1024 bytes",
                        d.key
                    ));
                }
                if !values.insert(value.as_str()) {
                    return Err(format!("Duplicate value in dimension '{}'", d.key));
                }
            }
            if domains.insert(d.key.as_str(), values).is_some() {
                return Err(format!("Duplicate dimension '{}'", d.key));
            }
        }
        Ok(Self(domains))
    }

    pub(super) fn check(&self, filters: &Filters) -> Result<(), String> {
        for (dimension, selected) in filters {
            if !valid_key(dimension) {
                return Err("Invalid filter dimension key".into());
            }
            let values = self
                .0
                .get(dimension.as_str())
                .ok_or_else(|| format!("Unknown filter dimension '{dimension}'"))?;
            if selected.is_empty() {
                return Err(format!(
                    "Empty filter on '{dimension}'. Remove the filter to include all values"
                ));
            }
            let mut seen = BTreeSet::new();
            for value in selected {
                if !values.contains(value.as_str()) {
                    return Err(format!("Unknown filter value for '{dimension}'"));
                }
                if !seen.insert(value) {
                    return Err(format!("Duplicate filter value for '{dimension}'"));
                }
            }
        }
        Ok(())
    }

    /// Borrow shared domains so a Target can reuse a large value set in many matrices.
    pub(super) fn axes<'m>(
        &'m self,
        keys: &'m [String],
    ) -> Result<BTreeMap<&'m str, &'m BTreeSet<&'a str>>, String> {
        super::references("dimension", keys, &self.0)?;
        Ok(keys
            .iter()
            .map(|key| (key.as_str(), &self.0[key.as_str()]))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain(values: &[&str]) -> Dimension {
        Dimension {
            key: "locale".into(),
            values: values.iter().map(|v| v.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn filters_are_explicit_subsets_of_declared_values() {
        let dims = [domain(&["United States", "Việt Nam"])];
        assert!(validate_filters(&dims, &Filters::new()).is_ok());
        let filter = |values| Filters::from([("locale".into(), values)]);
        assert!(validate_filters(&dims, &filter(vec!["Việt Nam".into()])).is_ok());
        for invalid in [
            filter(vec!["UK".into()]),
            filter(vec!["Việt Nam".into(); 2]),
            filter(vec![]),
            Filters::from([("typo".into(), vec!["Việt Nam".into()])]),
        ] {
            assert!(validate_filters(&dims, &invalid).is_err());
        }
    }

    #[test]
    fn reject_ambiguous_and_empty_domains_before_planning() {
        for invalid in [
            vec![domain(&[])],
            vec![domain(&[" "])],
            vec![domain(&["one", "one"])],
            vec![domain(&["one"]), domain(&["two"])],
            vec![domain(&["v"; 1025])],
        ] {
            assert!(validate_filters(&invalid, &Filters::new()).is_err());
        }
    }
}
