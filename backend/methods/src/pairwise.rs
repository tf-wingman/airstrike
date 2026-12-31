//! Select and measure factor pairs within one case family. Never expand the
//! whole Cartesian product. A pair counts only if some complete row admits it.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

type Row = Vec<usize>;
type Cell = (usize, usize); // factor index, level index
type Pair = (Cell, Cell); // ordered by factor index
type Pairs = BTreeSet<Pair>;
const UNSET: usize = usize::MAX;

// Bound expansion of untrusted descriptions, including size of the gap report.
// Exceeding a limit is an explicit gap. Never count a partial search as coverage.
const MAX_PAIRS: usize = 4096;
const MAX_ROWS: usize = 8192;
const MAX_WORK: usize = 8_000_000;
const TOO_LARGE: &str = "pairwise limit exceeded, split the case family";

struct Matrix<'a> {
    factors: Vec<(&'a str, &'a [Value])>,
    forbidden: Vec<Vec<Cell>>,
    required: Vec<Row>,
    sample: bool,
}

fn spend(work: &mut usize, amount: usize) -> Result<()> {
    *work = work.checked_sub(amount).context(TOO_LARGE)?;
    Ok(())
}

fn pairs(row: &[usize]) -> impl Iterator<Item = Pair> + '_ {
    row.iter().copied().enumerate().flat_map(move |left| {
        row.iter()
            .copied()
            .enumerate()
            .skip(left.0 + 1)
            .map(move |right| (left, right))
    })
}

impl<'a> Matrix<'a> {
    fn parse(params: &'a Value) -> Result<Self> {
        let object = params.as_object().context("expected pairwise parameters")?;
        for key in object.keys() {
            ensure!(
                matches!(
                    key.as_str(),
                    "factors" | "constraints" | "required" | "selection"
                ),
                "unknown pairwise parameter {key}"
            );
        }
        let selection = &params["selection"];
        ensure!(
            selection == "pairwise" || selection == "sample",
            "expected pairwise or sample selection"
        );
        let factors = params["factors"]
            .as_object()
            .context("expected factors object")?;
        ensure!(factors.len() >= 2, "pairwise needs at least two factors");
        ensure!(factors.len() <= 32, TOO_LARGE);
        let mut model = Self {
            factors: vec![],
            forbidden: vec![],
            required: vec![],
            sample: selection == "sample",
        };
        let mut pair_count = 0;
        let mut levels_seen = 0;
        for (name, levels) in factors {
            ensure!(!name.trim().is_empty(), "blank factor name");
            let levels = levels.as_array().context("levels must be an array")?;
            ensure!(!levels.is_empty(), "no levels for {name}");
            ensure!(name.len() <= 128 && levels.len() <= MAX_PAIRS, TOO_LARGE);
            pair_count += levels_seen * levels.len();
            ensure!(pair_count <= MAX_PAIRS, TOO_LARGE);
            levels_seen += levels.len();
            for (index, level) in levels.iter().enumerate() {
                ensure!(
                    !level.is_array() && !level.is_object(),
                    "{name} levels must be JSON scalars"
                );
                ensure!(level.as_str().is_none_or(|s| s.len() <= 128), TOO_LARGE);
                ensure!(
                    !levels[..index].contains(level),
                    "duplicate level in {name}"
                );
            }
            model.factors.push((name, levels));
        }
        model.factors.sort_by_key(|f| f.0);
        let constraints = params["constraints"]
            .as_array()
            .context("expected constraints array")?;
        ensure!(constraints.len() <= 256, TOO_LARGE);
        for constraint in constraints {
            let cells = constraint
                .as_object()
                .context("expected a constraint object")?;
            ensure!(!cells.is_empty(), "empty exclusion constraint");
            let blocked = cells
                .iter()
                .map(|(key, value)| {
                    let i = model
                        .factors
                        .iter()
                        .position(|f| f.0 == key)
                        .with_context(|| format!("unknown constraint factor {key}"))?;
                    Ok((i, model.level(i, value)?))
                })
                .collect::<Result<_>>()?;
            model.forbidden.push(blocked);
        }
        let mut work = MAX_WORK;
        let mut row = vec![UNSET; model.factors.len()];
        ensure!(
            model.complete(&mut row, None, &mut work)?,
            "constraints exclude all rows"
        );
        if let Some(required) = params.get("required") {
            let rows = required.as_array().context("expected required row array")?;
            ensure!(rows.len() <= MAX_ROWS, TOO_LARGE);
            let mut unique = BTreeSet::new();
            for row in rows {
                ensure!(
                    row.as_object()
                        .is_some_and(|r| r.len() == model.factors.len()),
                    "required row must contain exactly the declared factors"
                );
                let values = model.project(row, &mut work)?;
                ensure!(unique.insert(values.clone()), "duplicate required row");
                model.required.push(values);
            }
        }
        Ok(model)
    }

    fn level(&self, i: usize, value: &Value) -> Result<usize> {
        let (name, levels) = self.factors[i];
        levels
            .iter()
            .position(|v| v == value)
            .with_context(|| format!("undeclared level for {name}"))
    }

    fn forbidden(&self, row: &[usize]) -> bool {
        self.forbidden
            .iter()
            .any(|cells| cells.iter().all(|&(i, v)| row[i] == v))
    }

    // Case inputs may include unrelated values. Only the declared factors participate.
    fn project(&self, inputs: &Value, work: &mut usize) -> Result<Row> {
        spend(
            work,
            self.factors.len() * (self.factors.len() + self.forbidden.len())
                + self.factors.iter().map(|f| f.1.len()).sum::<usize>(),
        )?;
        let row = self
            .factors
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                let value = inputs
                    .get(name)
                    .with_context(|| format!("missing factor {name}"))?;
                self.level(i, value)
            })
            .collect::<Result<Row>>()?;
        ensure!(!self.forbidden(&row), "row violates a pairwise constraint");
        Ok(row)
    }

    fn describe(&self, cells: impl IntoIterator<Item = Cell>) -> Value {
        let mut row = json!({});
        for (i, value) in cells {
            let (name, levels) = self.factors[i];
            row[name] = levels[value].clone();
        }
        row
    }

    fn missing(&self, all: &Pairs, covered: &Pairs) -> Vec<Value> {
        all.difference(covered)
            .map(|&(left, right)| self.describe([left, right]))
            .collect()
    }

    // Resolve indirect exclusions. For selection only, prefer values that
    // cover more missing pairs, breaking ties by the declared level order.
    fn complete(&self, row: &mut Row, missing: Option<&Pairs>, work: &mut usize) -> Result<bool> {
        spend(work, (1 + self.forbidden.len()) * row.len())?;
        if self.forbidden(row) {
            return Ok(false);
        }
        let Some(i) = row.iter().position(|&v| v == UNSET) else {
            return Ok(true);
        };
        let mut choices: Vec<_> = (0..self.factors[i].1.len()).collect();
        if let Some(gaps) = missing {
            spend(work, choices.len() * row.len())?;
            choices.sort_by_cached_key(|&v| {
                let cell = (i, v);
                let gain = row
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|&other| {
                        other.1 != UNSET && gaps.contains(&(other.min(cell), other.max(cell)))
                    })
                    .count();
                std::cmp::Reverse(gain)
            });
        }
        for value in choices {
            row[i] = value;
            if self.complete(row, missing, work)? {
                return Ok(true);
            }
        }
        row[i] = UNSET;
        Ok(false)
    }

    // Derive the denominator only from factor definitions and constraints.
    fn feasible(&self, work: &mut usize) -> Result<Pairs> {
        let mut all = Pairs::new();
        let mut row = vec![UNSET; self.factors.len()];
        for i in 0..self.factors.len() {
            for j in i + 1..self.factors.len() {
                for a in 0..self.factors[i].1.len() {
                    for b in 0..self.factors[j].1.len() {
                        row.fill(UNSET);
                        row[i] = a;
                        row[j] = b;
                        if self.forbidden.is_empty() || self.complete(&mut row, None, work)? {
                            all.insert(((i, a), (j, b)));
                        }
                    }
                }
            }
        }
        Ok(all)
    }

    fn rows(&self, inputs: &[Value], work: &mut usize) -> Result<BTreeSet<Row>> {
        ensure!(inputs.len() <= MAX_ROWS, TOO_LARGE);
        inputs.iter().map(|row| self.project(row, work)).collect()
    }
}

pub(crate) fn validate(params: &Value) -> Result<()> {
    Matrix::parse(params).map(|_| ())
}

pub(crate) fn validate_claim(params: &Value, variants: &[Value]) -> Result<()> {
    let model = Matrix::parse(params)?;
    ensure!(!variants.is_empty(), "missing pairwise variants");
    let mut work = MAX_WORK;
    let mut selected = BTreeSet::new();
    ensure!(variants.len() <= MAX_ROWS, TOO_LARGE);
    for variant in variants {
        selected.insert(model.project(&variant["inputs"], &mut work)?);
    }
    for required in &model.required {
        ensure!(
            selected.contains(required),
            "missing required row {}",
            model.describe(required.iter().copied().enumerate())
        );
    }
    let all = model.feasible(&mut work)?;
    let covered = selected.iter().flat_map(|r| pairs(r)).collect();
    ensure!(
        model.sample || all == covered,
        "incomplete pairwise coverage, missing {}",
        Value::Array(model.missing(&all, &covered))
    );
    Ok(())
}

/// Independently compare planned and executed raw input rows with the same
/// feasible pairs. Repeated attempts do not increase coverage.
pub fn pairwise_coverage(params: &Value, planned: &Value, executed: &Value) -> Result<Value> {
    let model = Matrix::parse(params)?;
    let mut work = MAX_WORK;
    let all = model.feasible(&mut work)?;
    let plan = model.rows(
        planned.as_array().context("expected planned rows")?,
        &mut work,
    )?;
    let actual = model.rows(
        executed.as_array().context("expected executed rows")?,
        &mut work,
    )?;
    ensure!(actual.is_subset(&plan), "executed row outside the plan");
    let planned: Pairs = plan.iter().flat_map(|r| pairs(r)).collect();
    let executed: Pairs = actual.iter().flat_map(|r| pairs(r)).collect();
    Ok(json!({
        "feasible":all.len(), "planned":planned.len(), "executed":executed.len(),
        "missing_planned":model.missing(&all,&planned),
        "missing_executed":model.missing(&all,&executed)
    }))
}

/// Preserve mandatory rows, then greedily cover feasible pairs up to the
/// row budget. Return any shortfall explicitly. This does not predict verdicts.
pub fn pairwise_selection(params: &Value, budget: usize) -> Result<Value> {
    let model = Matrix::parse(params)?;
    ensure!(
        budget >= model.required.len(),
        "{} required rows exceed budget {budget}",
        model.required.len()
    );
    let mut work = MAX_WORK;
    let mut missing = model.feasible(&mut work)?;
    let feasible = missing.len();
    let mut rows = model.required.clone();
    // When full coverage cannot fit, spread the sample across levels first.
    let n = model.factors.len();
    let sample = budget.saturating_mul(n * (n - 1) / 2) < feasible;
    let mut unseen: BTreeSet<Cell> = missing.iter().flat_map(|&(a, b)| [a, b]).collect();
    for row in &rows {
        for cell in row.iter().copied().enumerate() {
            unseen.remove(&cell);
        }
        for pair in pairs(row) {
            missing.remove(&pair);
        }
    }
    while rows.len() < budget && !missing.is_empty() {
        ensure!(rows.len() < MAX_ROWS, TOO_LARGE);
        let mut seed = missing.first().unwrap();
        if sample && !unseen.is_empty() {
            spend(&mut work, missing.len())?;
            seed = missing
                .iter()
                .find(|(a, b)| unseen.contains(a) && unseen.contains(b))
                .or_else(|| {
                    missing
                        .iter()
                        .find(|(a, b)| unseen.contains(a) || unseen.contains(b))
                })
                .context("no feasible pair for an uncovered level")?;
        }
        let &((i, a), (j, b)) = seed;
        let mut row = vec![UNSET; model.factors.len()];
        row[i] = a;
        row[j] = b;
        ensure!(
            model.complete(&mut row, Some(&missing), &mut work)?,
            "infeasible pair"
        );
        for pair in pairs(&row) {
            missing.remove(&pair);
        }
        for cell in row.iter().copied().enumerate() {
            unseen.remove(&cell);
        }
        rows.push(row);
    }
    let proposed: Vec<Value> = rows
        .iter()
        .map(|r| model.describe(r.iter().copied().enumerate()))
        .collect();
    Ok(json!({
        "rows":proposed, "feasible":feasible, "planned":feasible-missing.len(),
        "missing":model.missing(&missing, &Pairs::new()), "complete":missing.is_empty()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{method, validate_variants};

    fn variants(rows: &Value) -> Value {
        Value::Array(
            rows.as_array()
                .unwrap()
                .iter()
                .map(|inputs| json!({"inputs":inputs}))
                .collect(),
        )
    }

    #[test]
    fn representative_sample_cannot_claim_twenty_pairs() {
        let mut params = json!({
            "factors":{"runtime":[1,2,3,4],"storage":["a","b","c","d","e"]},
            "constraints":[], "selection":"pairwise"
        });
        let sample = pairwise_selection(&params, 5).unwrap();
        assert_eq!(sample["feasible"], 20);
        assert_eq!(sample["planned"], 5);
        assert_eq!(sample["complete"], false);
        assert_eq!(sample["missing"].as_array().unwrap().len(), 15);
        let rows = sample["rows"].as_array().unwrap();
        for key in ["runtime", "storage"] {
            let levels: BTreeSet<_> = rows.iter().map(|r| r[key].to_string()).collect();
            assert_eq!(
                levels.len(),
                params["factors"][key].as_array().unwrap().len()
            );
        }
        let cases = variants(&sample["rows"]);
        let error = validate_variants("pairwise", &params, &cases).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&sample["missing"][0].to_string())
        );
        params["selection"] = json!("sample");
        validate_variants("pairwise", &params, &cases).unwrap();
        let coverage =
            pairwise_coverage(&params, &sample["rows"], &json!([rows[0], rows[0]])).unwrap();
        assert_eq!(coverage["executed"], 1);
        assert_eq!(coverage["missing_planned"], sample["missing"]);
        assert_eq!(coverage["missing_executed"].as_array().unwrap().len(), 19);
    }

    #[test]
    fn independent_rows_cover_four_factors_in_any_run_order() {
        let params = json!({
            "factors":{"a":[0,1,2],"b":[0,1,2],"c":[0,1,2],"d":[false,true]},
            "constraints":[], "selection":"pairwise"
        });
        let mut rows: Vec<_> = (0..9)
            .map(|n| {
                let (a, b) = (n / 3, n % 3);
                json!({"a":a,"b":b,"c":(a+b)%3,"d":a!=b})
            })
            .collect();
        let planned = json!(rows);
        rows.reverse();
        let coverage = pairwise_coverage(&params, &planned, &json!(rows)).unwrap();
        for count in ["feasible", "planned", "executed"] {
            assert_eq!(coverage[count], 45);
        }
        let one = pairwise_coverage(&params, &planned, &json!([rows[0]])).unwrap();
        assert_eq!(one["executed"], 6);
    }

    #[test]
    fn constraints_can_exclude_a_pair_indirectly() {
        let params = json!({
            "factors":{"a":[0,1],"b":[0,1],"c":[0,1]},
            "constraints":[{"a":0,"c":0},{"b":1,"c":1}],
            "selection":"pairwise"
        });
        let plan = pairwise_selection(&params, 10).unwrap();
        assert_eq!(plan, pairwise_selection(&params, 10).unwrap());
        assert_eq!(plan["feasible"], 9);
        assert_eq!(plan["complete"], true);
        let coverage = pairwise_coverage(&params, &plan["rows"], &json!([])).unwrap();
        let gaps = coverage["missing_executed"].as_array().unwrap();
        assert!(!gaps.contains(&json!({"a":0,"b":1})));
        assert_eq!(gaps.len(), 9);
        assert!(pairwise_coverage(&params, &plan["rows"], &json!([{"a":0,"b":1,"c":0}])).is_err());
    }

    #[test]
    fn check_all_nonempty_subsets_of_three_binary_factors_against_brute_force() {
        let rows: Vec<_> = (0..8)
            .map(|n| json!({"a":n&1, "b":(n>>1)&1, "c":n>>2}))
            .collect();
        for mask in 1..256 {
            let (allowed, forbidden): (Vec<_>, Vec<_>) = rows
                .iter()
                .enumerate()
                .partition(|(i, _)| mask & (1 << i) != 0);
            let params = json!({
                "factors":{"a":[0,1],"b":[0,1],"c":[0,1]},
                "constraints":forbidden.iter().map(|p| p.1).collect::<Vec<_>>(),
                "selection":"pairwise"
            });
            let mut expected = BTreeSet::new();
            for (_, r) in &allowed {
                for (left, right) in [("a", "b"), ("a", "c"), ("b", "c")] {
                    expected.insert((left, r[left].to_string(), right, r[right].to_string()));
                }
            }
            let plan = pairwise_selection(&params, 8).unwrap();
            assert_eq!(plan["feasible"], expected.len());
            assert_eq!(plan["complete"], true);
            validate_claim(&params, variants(&plan["rows"]).as_array().unwrap()).unwrap();
            let coverage = pairwise_coverage(&params, &plan["rows"], &plan["rows"]).unwrap();
            assert_eq!(coverage["executed"], expected.len());
        }
    }

    #[test]
    fn full_pair_coverage_never_removes_a_required_triple() {
        let params = json!({
            "factors":{"a":[0,1],"b":[false,true],"c":["",null]},
            "constraints":[], "required":[{"a":1,"b":true,"c":null}], "selection":"pairwise"
        });
        assert!(pairwise_selection(&params, 0).is_err());
        let plan = pairwise_selection(&params, 8).unwrap();
        assert_eq!(plan["rows"][0], params["required"][0]);
        let alternate = json!([
            {"a":0,"b":false,"c":"","extra":"ignored"},
            {"a":0,"b":true,"c":null},{"a":1,"b":false,"c":null},{"a":1,"b":true,"c":""}
        ]);
        let covered = pairwise_coverage(&params, &alternate, &json!([])).unwrap();
        assert_eq!(covered["planned"], 12);
        let err = validate_variants("pairwise", &params, &variants(&alternate)).unwrap_err();
        assert!(err.to_string().contains("missing required row"));
        assert!(pairwise_coverage(&params, &alternate, &params["required"]).is_err());
    }

    #[test]
    fn invalid_models_and_unknown_input_values_are_never_counted() {
        let example = &method("pairwise").unwrap().example;
        for (key, value) in [
            ("constraints", json!([{}])),
            ("constraints", json!([{"role":"other"}])),
            ("constraints", json!([{"other":"admin"}])),
            ("constraints", json!([{"role":"admin"},{"role":"viewer"}])),
            ("required", json!([{"role":"admin"}])),
            ("required", json!([{"role":"viewer","mode":"empty"}])),
            ("factors", json!({"role":["admin","admin"],"mode":[0,1]})),
            ("selection", json!("complete")),
        ] {
            let mut invalid = example.clone();
            invalid[key] = value;
            assert!(validate(&invalid).is_err());
        }
        for value in [
            json!({"role":"admin"}),
            json!({"role":"admin","mode":false}),
        ] {
            assert!(pairwise_coverage(example, &json!([value]), &json!([])).is_err());
        }
    }

    #[test]
    fn large_products_stay_bounded_without_a_cartesian_expansion() {
        let factors: serde_json::Map<String, Value> = (0..20)
            .map(|i| (format!("f{i}"), json!([0, 1, 2, 3])))
            .collect();
        let mut params = json!({"factors": factors,"selection":"pairwise","constraints":[]});
        let result = pairwise_selection(&params, 100).unwrap();
        assert_eq!(result["feasible"], 190 * 16);
        assert_eq!(result["complete"], true);
        params["factors"]["extra"] = json!((0..100).collect::<Vec<_>>());
        assert!(
            pairwise_selection(&params, 100)
                .unwrap_err()
                .to_string()
                .contains("limit")
        );
    }
}
