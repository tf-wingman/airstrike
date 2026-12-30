//! Match explicit rows and prune partial combinations with the same rules.

use super::{Labels, MatrixProfile, definition_limits::*};
use std::collections::BTreeMap;

/// A bit per profile keeps matching bounded even when many profiles overlap.
#[derive(Clone, Copy, Default)]
pub struct ProfileMatches([u64; MATRIX_PROFILES.div_ceil(64)]);

impl ProfileMatches {
    fn insert(&mut self, index: usize) {
        self.0[index / 64] |= 1 << (index % 64);
    }

    pub fn is_empty(self) -> bool {
        self.0.iter().all(|&word| word == 0)
    }

    /// When only one profile remains, generation can use its filtered values
    /// directly. The unrestricted domain also has a single slot at index zero.
    pub fn single_index(self) -> Option<usize> {
        let mut result = None;
        for (i, &word) in self.0.iter().enumerate() {
            if word != 0 {
                if result.is_some() || !word.is_power_of_two() {
                    return None;
                }
                result = Some(64 * i + word.trailing_zeros() as usize);
            }
        }
        result
    }
}

#[derive(Default)]
struct Axis<'a> {
    constrained: ProfileMatches,
    values: BTreeMap<&'a str, ProfileMatches>,
}

impl Axis<'_> {
    fn narrow<'v>(
        &self,
        mut candidates: ProfileMatches,
        values: impl IntoIterator<Item = &'v str>,
    ) -> ProfileMatches {
        // A profile accepts any value on dimensions it leaves unspecified.
        let mut accepted = self.constrained.0.map(|word| !word);
        for value in values {
            if let Some(allowed) = self.values.get(value) {
                for (word, add) in accepted.iter_mut().zip(allowed.0) {
                    *word |= add;
                }
            }
        }
        for (word, mask) in candidates.0.iter_mut().zip(accepted) {
            *word &= mask;
        }
        candidates
    }
}

/// One index per matrix. Check references against shared dimension domains
/// separately, so changing local selections never invalidates a profile.
pub struct MatrixProfiles<'a> {
    axes: BTreeMap<&'a str, Axis<'a>>,
    all: ProfileMatches,
}

impl<'a> MatrixProfiles<'a> {
    pub fn new(profiles: &'a [MatrixProfile]) -> Result<Self, String> {
        if profiles.len() > MATRIX_PROFILES {
            return Err(format!("At most {MATRIX_PROFILES} profiles are supported"));
        }
        let mut index = Self {
            axes: BTreeMap::new(),
            all: ProfileMatches::default(),
        };
        // Without profiles the matrix has one unconstrained domain.
        if profiles.is_empty() {
            index.all.insert(0);
        }
        for (i, profile) in profiles.iter().enumerate() {
            index.all.insert(i);
            if profile.when.is_empty() {
                return Err(format!("Profile {} needs at least one dimension", i + 1));
            }
            for (key, values) in &profile.when {
                if values.is_empty() {
                    return Err(format!("Empty filter on '{key}' in profile {}", i + 1));
                }
                let axis = index.axes.entry(key).or_default();
                axis.constrained.insert(i);
                for value in values {
                    axis.values.entry(value).or_default().insert(i);
                }
            }
        }
        Ok(index)
    }

    pub fn all(&self) -> ProfileMatches {
        self.all
    }

    /// Keep the profiles compatible with one more dimension of a partial row.
    pub fn narrow(&self, candidates: ProfileMatches, key: &str, value: &str) -> ProfileMatches {
        self.axes
            .get(key)
            .map_or(candidates, |axis| axis.narrow(candidates, [value]))
    }

    /// Discard profiles that cannot match any of the locally selected values.
    pub fn narrow_to_any(
        &self,
        candidates: ProfileMatches,
        key: &str,
        values: &[String],
    ) -> ProfileMatches {
        if values.is_empty() {
            return ProfileMatches::default();
        }
        self.axes.get(key).map_or(candidates, |axis| {
            axis.narrow(candidates, values.iter().map(String::as_str))
        })
    }

    /// A complete row must satisfy every condition of at least one profile.
    pub fn matches(&self, config: &Labels) -> bool {
        let mut candidates = self.all;
        for (key, axis) in &self.axes {
            candidates = axis.narrow(candidates, config.get(*key).map(String::as_str));
            if candidates.is_empty() {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matching_keeps_related_values_together_across_axes_and_prefixes() {
        let profiles: Vec<MatrixProfile> = serde_json::from_value(json!([
            {"when":{"platform":["phone"],"format":["png","jpg"]}},
            {"when":{"platform":["tablet"],"format":["pdf"]}},
            {"when":{"format":["svg"]}}
        ]))
        .unwrap();
        let index = MatrixProfiles::new(&profiles).unwrap();
        let all = index.all();
        let phone = index.narrow(all, "platform", "phone");
        assert!(index.narrow(phone, "format", "pdf").is_empty());
        assert!(!index.narrow(phone, "format", "svg").is_empty());
        assert!(!index.narrow(phone, "format", "jpg").is_empty());
        let raster = index.narrow_to_any(all, "format", &["png".into(), "jpg".into()]);
        assert!(index.narrow(raster, "platform", "tablet").is_empty());
        assert!(!index.narrow(raster, "platform", "phone").is_empty());
        assert!(!index.matches(&Labels::from([("format".into(), "pdf".into())])));
        assert!(index.matches(&Labels::from([("format".into(), "svg".into())])));
        assert!(!index.matches(&Labels::new()));
        assert!(MatrixProfiles::new(&[]).unwrap().matches(&Labels::new()));
    }

    #[test]
    fn every_profile_slot_can_match_independently() {
        let profiles: Vec<_> = (0..MATRIX_PROFILES)
            .map(|i| MatrixProfile {
                when: [("v".into(), vec![i.to_string()])].into(),
                ..Default::default()
            })
            .collect();
        let index = MatrixProfiles::new(&profiles).unwrap();
        assert_eq!(index.all().single_index(), None);
        for i in 0..MATRIX_PROFILES {
            assert!(index.matches(&Labels::from([("v".into(), i.to_string())])));
            assert_eq!(
                index
                    .narrow(index.all(), "v", &i.to_string())
                    .single_index(),
                Some(i)
            );
        }
        let pair = index.narrow_to_any(index.all(), "v", &["0".into(), "64".into()]);
        assert_eq!(pair.single_index(), None);
        assert_eq!(index.narrow(pair, "v", "1").single_index(), None);
        assert!(!index.matches(&Labels::from([("v".into(), "other".into())])));
    }
}
