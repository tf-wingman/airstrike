use super::MAX_OBLIGATIONS;
use airstrike_model::{Dimension, Filters, Labels};

// A known-incomplete preview needs enough examples to narrow its scope.
// Avoid filling the full manifest budget with rows that cannot be accepted.
const SAMPLE_ROWS: usize = 128;

/// Mixed-radix iteration over a validated matrix, without first materializing
/// its cross product. Unselected rows are kept whenever the full grid fits.
/// For a larger grid the caller must disclose a narrowed denominator.
pub struct Configurations<'a> {
    axes: Vec<(&'a str, &'a [String])>,
    next: usize,
    limit: usize,
    pub narrowed: bool,
    pub truncated: bool,
}

impl<'a> Configurations<'a> {
    pub fn new(dims: &'a [Dimension], filters: &'a Filters, columns: usize) -> Self {
        let ceiling = MAX_OBLIGATIONS / columns.max(1);
        let count = |axes: &[(&str, &[String])]| {
            axes.iter()
                .fold(1usize, |n, (_, vals)| n.saturating_mul(vals.len()))
        };
        let mut axes: Vec<_> = dims
            .iter()
            .map(|d| (d.key.as_str(), d.values.as_slice()))
            .collect();
        let mut narrowed = false;
        if count(&axes) > ceiling {
            for (name, values) in &mut axes {
                if let Some(selected) = filters.get(*name) {
                    narrowed |= selected.len() < values.len();
                    *values = selected;
                }
            }
        }
        let rows = count(&axes);
        Self {
            axes,
            next: 0,
            limit: if rows > ceiling {
                ceiling.min(SAMPLE_ROWS)
            } else {
                rows
            },
            narrowed,
            truncated: rows > ceiling,
        }
    }
}

impl Iterator for Configurations<'_> {
    type Item = Labels;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next == self.limit {
            return None;
        }
        let mut ordinal = self.next;
        self.next += 1;
        let mut config = Labels::new();
        for (name, values) in self.axes.iter().rev() {
            let index = ordinal % values.len();
            config.insert((*name).into(), values[index].clone());
            ordinal /= values.len();
        }
        Some(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_inventory_produces_one_default_configuration() {
        let rows = Configurations::new(&[], &Filters::new(), 2).collect::<Vec<_>>();
        assert_eq!(rows, [Labels::new()]);
    }

    #[test]
    fn count_saturates_and_a_tight_slice_can_still_be_complete() {
        let dims: Vec<_> = (0..64)
            .map(|i| Dimension {
                key: format!("d{i}"),
                values: vec!["a".into(), "b".into()],
                ..Default::default()
            })
            .collect();
        assert!(Configurations::new(&dims, &Filters::new(), 1).truncated);
        let mut filters: Filters = dims
            .iter()
            .map(|d| (d.key.clone(), vec!["b".into()]))
            .collect();
        let mut rows = Configurations::new(&dims, &filters, 2);
        assert!(rows.narrowed);
        assert!(!rows.truncated);
        let only = rows.next().unwrap();
        assert_eq!(only.len(), 64);
        assert!(only.values().all(|v| v == "b"));
        assert!(rows.next().is_none());
        filters.insert("d0".into(), Vec::new());
        assert_eq!(Configurations::new(&dims, &filters, 2).count(), 0);
    }
}
