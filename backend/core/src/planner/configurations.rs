use super::MAX_OBLIGATIONS;
use airstrike_model::{ConfigurationRange, ConfigurationSlice, Dimension, Filters, Labels};

// A known-incomplete preview needs enough examples to narrow its scope.
// Avoid filling the full manifest budget with rows that cannot be accepted.
const SAMPLE_ROWS: usize = 128;

/// All grids use the same one-based windows after dimension and Host filters.
pub(super) fn slice_range(
    total: u64,
    request: &ConfigurationSlice,
) -> Result<ConfigurationRange, String> {
    if request.number == 0 || !(1..=MAX_OBLIGATIONS as u32).contains(&request.rows) {
        return Err(format!(
            "Slices start at 1 and contain 1 to {MAX_OBLIGATIONS} configuration rows"
        ));
    }
    if total == 0 {
        return Err("No configuration matches all of the selected filters".into());
    }
    let size = u64::from(request.rows);
    let slices = u32::try_from(total.div_ceil(size))
        .map_err(|_| "Too many slices. Narrow the configuration filters first")?;
    if request.number > slices {
        return Err(format!("Select a slice between 1 and {slices}"));
    }
    let offset = u64::from(request.number - 1) * size;
    Ok(ConfigurationRange {
        first: offset + 1,
        last: (offset + size).min(total),
        total,
        slices,
    })
}

/// Mixed-radix iteration over a validated matrix, without first materializing
/// its cross product. Unselected rows are kept whenever the full grid fits.
/// For a larger grid the caller must disclose a narrowed denominator.
pub struct Configurations<'a> {
    axes: Vec<(&'a str, &'a [String])>,
    next: u64,
    limit: u64,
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
                ceiling.min(SAMPLE_ROWS) as u64
            } else {
                rows as u64
            },
            narrowed,
            truncated: rows > ceiling,
        }
    }

    /// Jump to a mixed-radix offset directly. The axes contain only values
    /// admitted by all three filters, in the author's original value order.
    pub fn slice(
        dims: &'a [Dimension],
        filters: &'a Filters,
        columns: usize,
        request: &ConfigurationSlice,
    ) -> Result<(Self, ConfigurationRange), String> {
        let axes: Vec<_> = dims
            .iter()
            .map(|dim| {
                let values = filters.get(&dim.key).unwrap_or(&dim.values);
                (dim.key.as_str(), values.as_slice())
            })
            .collect();
        let total = axes
            .iter()
            .fold(1u64, |n, (_, values)| n.saturating_mul(values.len() as u64));
        let range = slice_range(total, request)?;
        let next = range.first - 1;
        let ceiling = (MAX_OBLIGATIONS / columns.max(1)) as u64;
        let truncated = range.last - next > ceiling;
        let limit = if truncated {
            next + ceiling.min(SAMPLE_ROWS as u64)
        } else {
            range.last
        };
        Ok((
            Self {
                axes,
                next,
                limit,
                narrowed: true,
                truncated,
            },
            range,
        ))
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
            let index = ordinal % values.len() as u64;
            config.insert((*name).into(), values[index as usize].clone());
            ordinal /= values.len() as u64;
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
        let request = ConfigurationSlice {
            number: 1,
            rows: MAX_OBLIGATIONS as u32,
        };
        assert!(matches!(
            Configurations::slice(&dims, &Filters::new(), 1, &request),
            Err(reason) if reason.contains("Too many slices")
        ));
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

    #[test]
    fn oversized_slice_samples_from_its_own_offset_and_preserves_the_requested_bounds() {
        let dimensions = [Dimension {
            key: "index".into(),
            values: (0..601).map(|i| i.to_string()).collect(),
            ..Default::default()
        }];
        let filters = Filters::new();
        let mut request = ConfigurationSlice {
            number: 2,
            rows: 300,
        };
        let (rows, range) = Configurations::slice(&dimensions, &filters, 64, &request).unwrap();
        assert!(rows.truncated);
        assert_eq!(
            (range.first, range.last, range.total, range.slices),
            (301, 600, 601, 3)
        );
        let sampled = rows.map(|row| row["index"].clone()).collect::<Vec<_>>();
        assert_eq!(sampled.len(), SAMPLE_ROWS);
        assert_eq!(sampled[0], "300");
        assert_eq!(sampled[SAMPLE_ROWS - 1], (299 + SAMPLE_ROWS).to_string());

        request.number = 3;
        let (mut rows, range) = Configurations::slice(&dimensions, &filters, 64, &request).unwrap();
        assert!(!rows.truncated);
        assert_eq!((range.first, range.last), (601, 601));
        assert_eq!(rows.next().unwrap()["index"], "600");
        assert!(rows.next().is_none());
    }
}
