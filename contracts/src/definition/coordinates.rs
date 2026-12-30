//! A rank/select index over a union of Cartesian products and named points.
//! Parameters sort by key and values retain their shared declaration order.
//! Profiles sharing a suffix reuse the same index node. Even a million-row
//! regular grid needs just one node per dimension plus its terminal.

use super::{
    Definition, Dimension, Exclusion, Filters, Labels, SpecMatrix, definition_limits as limits,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[cfg(test)]
mod tests;

type Key = (usize, usize); // parameter and value positions, never display labels
type Axis = (usize, Vec<usize>);

struct Term {
    source: usize,
    exclude: bool,
    axes: Vec<Axis>,
}

struct Edge {
    key: Key,
    child: usize,
    // Exclusive ordinal within the parent, including its terminal if present.
    end: u64,
}

#[derive(Default)]
struct Node {
    sources: Vec<usize>,
    edges: Vec<Edge>,
    count: u64,
}

struct Domains<'a> {
    dimensions: Vec<&'a Dimension>,
    ranks: Vec<BTreeMap<&'a str, usize>>,
}

impl Domains<'_> {
    fn axis(&self, key: &str) -> Option<usize> {
        self.dimensions
            .binary_search_by_key(&key, |d| d.key.as_str())
            .ok()
    }
}

pub struct CoordinateIndex<'a> {
    domains: Domains<'a>,
    nodes: Vec<Node>,
    root: usize,
    pub(super) build_work: usize,
}

impl SpecMatrix {
    pub fn product_index<'a>(
        &self,
        def: &'a Definition,
        filters: &Filters,
    ) -> Result<CoordinateIndex<'a>, String> {
        if self.product.is_none() {
            return Err("This matrix contains handpicked configurations".into());
        }
        if filters.keys().any(|key| !self.dimensions.contains(key)) {
            return Err("Filter refers to a parameter outside this matrix".into());
        }
        let mut builder = CoordinateBuilder::new(&def.dimensions)?;
        builder.product(0, self, &def.exclusions, filters)?;
        builder.finish()
    }
}

impl CoordinateIndex<'_> {
    /// The caller can still read an early page when the exact size exceeds u64.
    /// Never advertise a saturated value as an exact count.
    pub fn total(&self) -> Option<u64> {
        let count = self.nodes[self.root].count;
        (count != u64::MAX).then_some(count)
    }

    /// Fetch a zero-based row and the sources contributing it without
    /// walking or allocating preceding configurations.
    pub fn get(&self, mut ordinal: u64) -> Option<(Labels, &[usize])> {
        let mut config = Labels::new();
        let mut node = &self.nodes[self.root];
        if ordinal >= node.count {
            return None;
        }
        loop {
            if ordinal == 0 && !node.sources.is_empty() {
                return Some((config, &node.sources));
            }
            let i = node.edges.partition_point(|e| e.end <= ordinal);
            let edge = node.edges.get(i)?;
            ordinal -= if i == 0 {
                u64::from(!node.sources.is_empty())
            } else {
                node.edges[i - 1].end
            };
            let (axis, rank) = edge.key;
            let d = self.domains.dimensions[axis];
            config.insert(d.key.clone(), d.values[rank].clone());
            node = &self.nodes[edge.child];
        }
    }

    /// Return None for a missing axis, extra axis, unknown value or unsupported row.
    pub fn position(&self, config: &Labels) -> Option<u64> {
        self.rank(config).filter(|&n| n != u64::MAX)
    }

    /// Membership remains exact even for coordinates beyond a u64 ordinal.
    pub fn contains(&self, config: &Labels) -> bool {
        self.rank(config).is_some()
    }

    fn rank(&self, config: &Labels) -> Option<u64> {
        let mut node = &self.nodes[self.root];
        let mut position = 0u64;
        for (key, value) in config {
            let axis = self.domains.axis(key)?;
            let rank = self.domains.ranks[axis].get(value.as_str())?;
            let i = node
                .edges
                .binary_search_by_key(&(axis, *rank), |e| e.key)
                .ok()?;
            let start = if i == 0 {
                u64::from(!node.sources.is_empty())
            } else {
                node.edges[i - 1].end
            };
            position = position.saturating_add(start);
            node = &self.nodes[node.edges[i].child];
        }
        (!node.sources.is_empty()).then_some(position)
    }
}

/// Build an index from validated Target declarations. Source numbers belong
/// to the caller. They let the planner merge matching rows across matrices
/// without losing the originating decisions or duplicating configurations.
pub struct CoordinateBuilder<'a> {
    domains: Domains<'a>,
    terms: Vec<Term>,
    work: Work,
}

// Overlapping conditions can fragment an otherwise tiny product. Bound
// index construction by work on the declarations, never by logical rows.
const MAX_WORK: usize = 2_000_000;
struct Work(usize);

impl Work {
    fn charge(&mut self, amount: usize) -> Result<(), String> {
        self.0 = self.0.checked_sub(amount).ok_or(
            "Matrix index is too complex. Narrow the selection or simplify overlapping profiles.",
        )?;
        Ok(())
    }
}

impl<'a> CoordinateBuilder<'a> {
    pub fn new(dimensions: &'a [Dimension]) -> Result<Self, String> {
        if dimensions.len() > limits::DIMENSIONS {
            return Err("Too many parameters".into());
        }
        let mut dimensions: Vec<_> = dimensions.iter().collect();
        dimensions.sort_unstable_by_key(|d| &d.key);
        if dimensions.windows(2).any(|p| p[0].key == p[1].key) {
            return Err("Repeated parameter".into());
        }
        let mut ranks = Vec::new();
        for d in &dimensions {
            let map: BTreeMap<_, _> = d
                .values
                .iter()
                .enumerate()
                .map(|(i, v)| (v.as_str(), i))
                .collect();
            if map.len() != d.values.len() || !(1..=limits::DIMENSION_VALUES).contains(&map.len()) {
                return Err(format!("Invalid domain for '{}'", d.key));
            }
            ranks.push(map);
        }
        Ok(Self {
            domains: Domains { dimensions, ranks },
            terms: Vec::new(),
            work: Work(MAX_WORK),
        })
    }

    pub fn point(&mut self, source: usize, config: &Labels) -> Result<(), String> {
        self.work.charge(1 + config.len())?;
        let mut axes = Vec::new();
        for (key, value) in config {
            let axis = self
                .domains
                .axis(key)
                .ok_or("Unknown parameter in configuration")?;
            let rank = self.domains.ranks[axis]
                .get(value.as_str())
                .ok_or("Unknown value in configuration")?;
            axes.push((axis, vec![*rank]));
        }
        self.terms.push(Term {
            source,
            exclude: false,
            axes,
        });
        Ok(())
    }

    /// Select a Cartesian domain, restricted by the matrix's local subsets,
    /// a union of supported profiles, invalid combinations and query filters.
    /// A caller controls whether a missing filter axis disqualifies a matrix
    /// (an explicit filter) or just limits placement (a Host attribute).
    pub fn product(
        &mut self,
        source: usize,
        matrix: &SpecMatrix,
        exclusions: &[Exclusion],
        filters: &Filters,
    ) -> Result<(), String> {
        if matrix.dimensions.len() > limits::DIMENSIONS {
            return Err("Too many matrix parameters".into());
        }
        let mut axes = Vec::new();
        for key in &matrix.dimensions {
            let id = self.domains.axis(key).ok_or("Unknown matrix parameter")?;
            let ranks = &self.domains.ranks[id];
            self.work.charge(ranks.len())?;
            let mut values: Vec<_> = (0..ranks.len()).collect();
            for set in [&matrix.values, filters] {
                if let Some(selected) = set.get(key) {
                    restrict(&mut values, selected, ranks)?;
                }
            }
            if values.is_empty() {
                return Ok(());
            }
            axes.push((id, values));
        }
        axes.sort_unstable_by_key(|a| a.0);
        if axes.windows(2).any(|p| p[0].0 == p[1].0) {
            return Err("Repeated matrix parameter".into());
        }
        let mut add = |when: &Filters, exclude| -> Result<(), String> {
            self.work.charge(1 + when.len())?;
            if when.keys().any(|key| !matrix.dimensions.contains(key)) {
                if exclude {
                    return Ok(());
                }
                return Err("Unused matrix parameter in profile".into());
            }
            // A profile may pick just one value out of a thousand. Only
            // copy the intersection, retaining shared domain order.
            let mut selected = Vec::with_capacity(axes.len());
            for (axis, domain) in &axes {
                let key = &self.domains.dimensions[*axis].key;
                let values = if let Some(allowed) = when.get(key) {
                    self.work.charge(allowed.len())?;
                    let ranks = &self.domains.ranks[*axis];
                    let mut values = Vec::new();
                    for value in allowed {
                        let rank = *ranks
                            .get(value.as_str())
                            .ok_or("Unknown parameter value in matrix filter")?;
                        if domain.binary_search(&rank).is_ok() {
                            values.push(rank);
                        }
                    }
                    if values.is_empty() {
                        return Ok(());
                    }
                    values.sort_unstable();
                    values.dedup();
                    values
                } else {
                    self.work.charge(domain.len())?;
                    domain.clone()
                };
                selected.push((*axis, values));
            }
            self.terms.push(Term {
                source,
                axes: selected,
                exclude,
            });
            Ok(())
        };
        if matrix.profiles.is_empty() {
            add(&Filters::new(), false)?;
        }
        for profile in &matrix.profiles {
            add(&profile.when, false)?;
        }
        for invalid in exclusions.iter().filter(|e| e.invalid) {
            add(&invalid.when, true)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<CoordinateIndex<'a>, String> {
        let mut nodes = Vec::new();
        let mut memo: Vec<_> = (0..=self.domains.dimensions.len())
            .map(|_| HashMap::new())
            .collect();
        let active = (0..self.terms.len()).collect();
        let root = self.build(0, active, &mut memo, &mut nodes)?;
        Ok(CoordinateIndex {
            build_work: MAX_WORK - self.work.0
                + self.domains.ranks.iter().map(BTreeMap::len).sum::<usize>(),
            domains: self.domains,
            nodes,
            root,
        })
    }

    /// All prefixes with the same surviving terms at this depth have exactly
    /// the same remaining rows. Cache even empty suffixes after exclusions.
    fn build(
        &mut self,
        depth: usize,
        active: Vec<usize>,
        memo: &mut [HashMap<Vec<usize>, usize>],
        nodes: &mut Vec<Node>,
    ) -> Result<usize, String> {
        if let Some(&id) = memo[depth].get(&active) {
            return Ok(id);
        }
        let mut include = BTreeSet::new();
        let mut exclude = BTreeSet::new();
        let mut branches = BTreeMap::<Key, Vec<usize>>::new();
        for &id in &active {
            let term = &self.terms[id];
            if let Some((axis, values)) = term.axes.get(depth) {
                self.work.charge(values.len())?;
                for &v in values {
                    branches.entry((*axis, v)).or_default().push(id);
                }
            } else if term.exclude {
                exclude.insert(term.source);
            } else {
                include.insert(term.source);
            }
        }
        let sources: Vec<_> = include.difference(&exclude).copied().collect();
        let mut node = Node {
            count: u64::from(!sources.is_empty()),
            sources,
            edges: Vec::new(),
        };
        for (key, surviving) in branches {
            if surviving.iter().all(|id| self.terms[*id].exclude) {
                continue;
            }
            let child = self.build(depth + 1, surviving, memo, nodes)?;
            if nodes[child].count > 0 {
                node.count = node.count.saturating_add(nodes[child].count);
                node.edges.push(Edge {
                    key,
                    child,
                    end: node.count,
                });
            }
        }
        let id = nodes.len();
        nodes.push(node);
        memo[depth].insert(active, id);
        Ok(id)
    }
}

fn restrict(
    values: &mut Vec<usize>,
    selected: &[String],
    ranks: &BTreeMap<&str, usize>,
) -> Result<(), String> {
    let mut keep = vec![false; ranks.len()];
    for v in selected {
        let rank = *ranks
            .get(v.as_str())
            .ok_or("Unknown parameter value in matrix filter")?;
        keep[rank] = true;
    }
    values.retain(|rank| keep[*rank]);
    Ok(())
}
