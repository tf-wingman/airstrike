//! Definition links include disabled cases and unticked requirements. A link
//! describes an implementation, never evidence that a particular run passed.
use super::*;
use std::collections::BTreeSet;

fn filters(
    matrix: &SpecMatrix,
    def: &Definition,
    test: &TestCase,
    rule: &Behavior,
) -> Option<Filters> {
    let mut when = test.when.clone();
    for (key, values) in &rule.when {
        let allowed: BTreeSet<_> = values.iter().collect();
        when.entry(key.clone())
            .and_modify(|v| v.retain(|val| allowed.contains(val)))
            .or_insert_with(|| values.clone());
    }
    if !test.hosts.is_empty() && matrix.dimensions.iter().any(|d| d == "host") {
        let hosts = &def.dimensions.iter().find(|d| d.key == "host")?.values;
        let pinned: BTreeSet<_> = test.hosts.iter().collect();
        when.entry("host".into())
            .or_insert_with(|| hosts.clone())
            .retain(|v| pinned.contains(v));
    }
    when.iter()
        .all(|(k, v)| matrix.dimensions.contains(k) && !v.is_empty())
        .then_some(when)
}

fn applies(intent: ProductIntent, expected: Option<&CellExpectation>, key: &str) -> bool {
    intent != ProductIntent::NotApplicable
        && expected.is_none_or(|e| e.behaviors.iter().any(|b| b == key))
}

// A common default needs at most two witnesses plus one probe per exception.
// If the default doesn't apply, only stored exceptions can contribute.
fn witnesses(
    product: &MatrixProduct,
    index: &CoordinateIndex<'_>,
    column: &str,
    key: &str,
    work: &mut usize,
) -> Vec<Labels> {
    let mut found = Vec::with_capacity(2);
    let default = product
        .columns
        .get(column)
        .and_then(|cell| cell.expected.as_ref());
    let accepts = |config: &Labels| {
        let (intent, expected) = product.cell(config, column);
        applies(intent, expected, key)
    };
    if applies(product.column_intent(column), default, key) {
        for n in 0..product.overrides.len() as u64 + 2 {
            let Some((config, _)) = index.get(n) else {
                break;
            };
            *work = work.saturating_sub(config.len() + 1);
            if accepts(&config) {
                found.push(config);
                if found.len() == 2 {
                    break;
                }
            }
        }
    } else {
        for (config, cells) in &product.overrides {
            *work = work.saturating_sub(config.len() + 1);
            if cells.contains_key(column) && index.contains(config) && accepts(config) {
                found.push(config.clone());
                if found.len() == 2 {
                    break;
                }
            }
        }
    }
    found
}

impl ProductCaseQuery {
    /// Page the declaration-level join. The cursor counts candidate matches,
    /// including rejected ones, so an empty page can still advance.
    pub fn read(&self, def: &Definition) -> Result<ProductCasePage, String> {
        let rules: BTreeMap<_, _> = def.behaviors.iter().map(|b| (&b.key, b)).collect();
        let mut candidates: BTreeMap<String, Vec<_>> = BTreeMap::new();
        for test in &def.cases {
            if !self.case.is_empty() && test.key != self.case {
                continue;
            }
            let keys: BTreeSet<_> = test.steps.iter().flat_map(|step| &step.behaviors).collect();
            for key in keys {
                let Some(&rule) = rules.get(key) else {
                    continue;
                };
                for column in [format!("action:{}", rule.action), format!("behavior:{key}")] {
                    candidates.entry(column).or_default().push((test, rule));
                }
            }
        }
        let mut page = ProductCasePage {
            revision: self.revision,
            offset: self.offset,
            ..Default::default()
        };
        let mut work = 2_000_000usize;
        let mut bytes = 0;
        let mut offset = 0u64;
        for matrix in &def.matrices {
            let Some(product) = &matrix.product else {
                continue;
            };
            if !self.matrix.is_empty() && self.matrix != matrix.key {
                continue;
            }
            let mut previous: Option<(Filters, CoordinateIndex<'_>)> = None;
            for column in &matrix.columns {
                let Some(items) = candidates.get(column) else {
                    continue;
                };
                let skip = self.offset.saturating_sub(offset).min(items.len() as u64);
                offset += skip;
                for &(test, rule) in &items[skip as usize..] {
                    if work == 0 || bytes >= 2 * 1024 * 1024 || offset - self.offset >= 1024 {
                        page.next_offset = Some(offset);
                        return Ok(page);
                    }
                    offset += 1;
                    work = work.saturating_sub(1);
                    let Some(when) = filters(matrix, def, test, rule) else {
                        continue;
                    };
                    if previous.as_ref().is_none_or(|(f, _)| *f != when) {
                        let index = matrix.product_index(def, &when)?;
                        work = work.saturating_sub(index.build_work);
                        previous = Some((when, index));
                    }
                    let index = &previous.as_ref().unwrap().1;
                    let mut found = witnesses(product, index, column, &rule.key, &mut work);
                    if found.is_empty() {
                        continue;
                    }
                    let link = ProductCaseLink {
                        matrix: matrix.key.clone(),
                        case: test.key.clone(),
                        behavior: rule.key.clone(),
                        config: if found.len() == 1 { found.pop() } else { None },
                    };
                    bytes += serde_json::to_vec(&link).map_err(|e| e.to_string())?.len() + 1;
                    page.links.push(link);
                }
            }
        }
        if offset < self.offset {
            return Err("Cursor is outside the matrix case links".into());
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Definition {
        serde_json::from_value(json!({
            "dimensions":[{"key":"host","values":["one","two","three"]},{"key":"role","values":["editor","viewer"]}],
            "behaviors":[{"key":"saved","action":"save"},{"key":"denied","action":"save","when":{"role":["viewer"]}}],
            "cases":[{"key":"access","disabled":true,"hosts":["one","two"],"steps":[
              {"key":"s","action":"save","behaviors":["saved","denied"],"task":{"kind":"echo","text":""}}
            ]}],
            "matrices":[{"key":"docs","dimensions":["host","role"],"columns":["action:save"],
                "product":{"default":"off","overrides":[
                  {"config":{"host":"one","role":"viewer"},"cells":{"action:save":{"expected":{"text":"Refuse","behaviors":["denied"]}}}},
                  {"config":{"host":"two","role":"viewer"},"cells":{"action:save":{"intent":"not_applicable"}}}
                ]}}]
        })).unwrap()
    }

    #[test]
    fn conditional_checks_link_only_to_supported_coordinates_even_when_unticked() {
        let mut def = sample();
        let query = ProductCaseQuery::default();
        let links = query.read(&def).unwrap().links;
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].behavior, "denied");
        let config = links[0].config.as_ref().unwrap();
        assert_eq!(
            (config["host"].as_str(), config["role"].as_str()),
            ("one", "viewer")
        );
        assert_eq!(links[1].behavior, "saved");
        assert_eq!(links[1].config, None);
        def.matrices[0].product.as_mut().unwrap().columns.insert(
            "action:save".into(),
            serde_json::from_value(json!({"expected":{"text":"Review manually"}})).unwrap(),
        );
        assert_eq!(query.read(&def).unwrap().links, links[..1]);
        def.cases[0]
            .when
            .insert("role".into(), vec!["editor".into()]);
        assert!(query.read(&def).unwrap().links.is_empty());
    }

    #[test]
    fn only_one_witness_survives_even_when_the_last_override_is_far_away() {
        let mut def = sample();
        let matrix = &mut def.matrices[0];
        let product = matrix.product.as_mut().unwrap();
        product.default = ProductIntent::NotApplicable;
        product.overrides.clear();
        let mut config = Labels::from([
            ("host".into(), "two".into()),
            ("role".into(), "editor".into()),
        ]);
        for i in 0..12 {
            let key = format!("x{i}");
            config.insert(key.clone(), "9".into());
            matrix.dimensions.push(key.clone());
            def.dimensions.push(Dimension {
                key,
                values: (0..10).map(|v| v.to_string()).collect(),
                ..Default::default()
            });
        }
        product.set_intent(&config, "action:save", Some(CellIntent::Required));
        let links = ProductCaseQuery::default().read(&def).unwrap().links;
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].config, Some(config));
    }

    #[test]
    fn paging_can_skip_rejected_candidates_without_losing_or_repeating_the_next_match() {
        let mut def = sample();
        let case = def.cases.pop().unwrap();
        for i in 0..513 {
            let mut c = case.clone();
            c.key = i.to_string();
            if i < 512 {
                c.hosts = vec!["three".into()];
            }
            def.cases.push(c);
        }
        def.matrices[0]
            .values
            .insert("host".into(), vec!["one".into(), "two".into()]);
        let mut q = ProductCaseQuery::default();
        let page = q.read(&def).unwrap();
        assert!(page.links.is_empty());
        q.offset = page.next_offset.unwrap();
        let page = q.read(&def).unwrap();
        assert_eq!(page.links.len(), 2);
        assert!(page.links.iter().all(|link| link.case == "512"));
        assert_eq!(page.next_offset, None);
        q.offset = u64::MAX;
        assert!(q.read(&def).is_err());
    }
}
