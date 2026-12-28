use airstrike_model::{Labels, digest};
use std::collections::{BTreeMap, BTreeSet};

/// Cover every feasible pair in the supplied, already constrained rows.
/// A forward pass keeps witnesses for new pairs. A reverse pass removes
/// redundant rows only while every pair has another retained witness.
pub fn pairwise(rows: &[&Labels], seed: u32) -> BTreeSet<usize> {
    let Some(first) = rows.first() else {
        return BTreeSet::new();
    };
    let axes: Vec<_> = first
        .keys()
        .filter(|d| rows.iter().any(|r| r.get(*d) != first.get(*d)))
        .collect();
    if axes.len() <= 2 {
        return (0..rows.len()).collect();
    }
    let mut order: Vec<_> = (0..rows.len()).collect();
    if seed != 0 {
        order.sort_by_cached_key(|&i| digest(&(seed, rows[i])));
    }
    let mut witnesses = BTreeMap::new();
    let mut selected = BTreeSet::new();
    let mut pairs = Vec::new();
    for reverse in [false, true] {
        if reverse {
            order.reverse();
        }
        for &index in &order {
            if reverse && !selected.contains(&index) {
                continue;
            }
            let row = rows[index];
            pairs.clear();
            for (i, dim) in axes.iter().enumerate() {
                for (j, other) in axes.iter().enumerate().skip(i + 1) {
                    pairs.push((i, row.get(*dim), j, row.get(*other)));
                }
            }
            if !reverse && pairs.iter().any(|pair| !witnesses.contains_key(pair)) {
                selected.insert(index);
                for pair in &pairs {
                    *witnesses.entry(*pair).or_insert(0usize) += 1;
                }
            }
            if reverse && pairs.iter().all(|pair| witnesses[pair] > 1) {
                selected.remove(&index);
                for pair in &pairs {
                    *witnesses
                        .get_mut(pair)
                        .expect("selected pair has a witness") -= 1;
                }
            }
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Labels> {
        (0..8)
            .map(|i| {
                (0..3)
                    .map(|axis| (axis.to_string(), ((i >> axis) & 1).to_string()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn four_of_eight_witness_all_pairs_of_three_binary_axes() {
        let grid = rows();
        assert_eq!(
            pairwise(&grid.iter().collect::<Vec<_>>(), 0),
            BTreeSet::from([0, 3, 5, 6])
        );
    }

    #[test]
    fn retain_every_feasible_pair_for_each_constrained_binary_grid() {
        let grid = rows();
        for mask in 1..256 {
            let rows: Vec<_> = grid
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, row)| row)
                .collect();
            let held = pairwise(&rows, 73);
            for row in &rows {
                for (left, right) in [("0", "1"), ("0", "2"), ("1", "2")] {
                    assert!(
                        held.iter()
                            .any(|&i| rows[i][left] == row[left] && rows[i][right] == row[right])
                    );
                }
            }
        }
    }
}
