//! Paged reads share one coordinate order with the planner. An explicit
//! matrix keeps its own display order and never acquires implicit rows.
use super::*;
use std::{borrow::Cow, collections::BTreeSet};

impl MatrixProduct {
    pub fn variant(&self, config: Labels, columns: &[String]) -> MatrixVariant {
        let cells = columns
            .iter()
            .filter_map(|column| {
                let intent = Option::<CellIntent>::from(self.cell(&config, column).0)?;
                Some((column.clone(), intent))
            })
            .collect();
        MatrixVariant { config, cells }
    }
}

impl SpecMatrix {
    /// Resolve a single saved row, including the full coordinate when the user
    /// selected a filtered or pivoted cell. The ordinal is for display only.
    pub fn saved_row<'a>(
        &'a self,
        def: &Definition,
        config: &Labels,
    ) -> Option<(u64, Cow<'a, MatrixVariant>)> {
        if let Some(product) = &self.product {
            let index = self.product_index(def, &Filters::new()).ok()?;
            let ordinal = index.position(config)?;
            Some((
                ordinal,
                Cow::Owned(product.variant(config.clone(), &self.columns)),
            ))
        } else {
            let (n, row) = self
                .variants
                .iter()
                .enumerate()
                .find(|(_, r)| r.config == *config)?;
            Some((n as u64, Cow::Borrowed(row)))
        }
    }
}

impl MatrixPageRequest {
    /// For a pinned definition. Route handlers load the given revision before
    /// invoking this method. Any focus is resolved after applying all filters.
    pub fn read(&self, def: &Definition) -> Result<MatrixPage, String> {
        const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
        if !(1..=512).contains(&self.limit) {
            return Err("Request 1 to 512 configurations per page".into());
        }
        let matrix = def
            .matrices
            .iter()
            .find(|m| m.key == self.matrix)
            .ok_or("Unknown Spec Matrix")?;
        for (key, selected) in &self.when {
            let d = def
                .dimensions
                .iter()
                .find(|d| d.key == *key)
                .ok_or("Unknown parameter")?;
            if !matrix.dimensions.contains(key)
                || selected.is_empty()
                || selected.iter().any(|v| !d.values.contains(v))
                || selected.iter().collect::<BTreeSet<_>>().len() != selected.len()
            {
                return Err(format!("Invalid matrix filter for '{key}'"));
            }
        }
        let columns = if self.columns.is_empty() {
            &matrix.columns
        } else {
            let known: BTreeSet<_> = matrix.columns.iter().collect();
            let mut selected = BTreeSet::new();
            if self
                .columns
                .iter()
                .any(|c| !known.contains(c) || !selected.insert(c))
            {
                return Err("Unknown or repeated matrix column".into());
            }
            &self.columns
        };
        let product = matrix.product.as_ref();
        let index = product
            .map(|_| matrix.product_index(def, &self.when))
            .transpose()?;
        let explicit: Vec<_> = matrix
            .variants
            .iter()
            .filter(|r| {
                self.when
                    .iter()
                    .all(|(k, values)| r.config.get(k).is_some_and(|v| values.contains(v)))
            })
            .collect();
        let total = match &index {
            Some(idx) => idx
                .total()
                .filter(|&n| n <= MAX_SAFE_INTEGER)
                .ok_or("Narrow the matrix filters to get an exact page count")?,
            None => explicit.len() as u64,
        };
        let offset = match &self.focus {
            Some(config) => {
                let n = match &index {
                    Some(idx) => idx.position(config),
                    None => explicit
                        .iter()
                        .position(|r| &r.config == config)
                        .map(|i| i as u64),
                }
                .ok_or("The selected configuration is outside this matrix view")?;
                n - n % u64::from(self.limit)
            }
            None => self.offset,
        };
        if offset > total {
            return Err("Page offset is beyond the selected configurations".into());
        }
        let end = total.min(offset + u64::from(self.limit));
        if (end - offset) * columns.len() as u64 > 16_384 {
            return Err("Request fewer rows or columns per page (up to 16,384 cells)".into());
        }
        let mut rows = Vec::new();
        // A large expectation can be inherited many times. Account for its
        // encoded size before cloning into every cell in the response.
        let mut bytes = 4 * 1024 * 1024usize;
        let too_wide = "This page exceeds 4 MiB. Request fewer rows or columns.";
        for n in offset..end {
            let saved = explicit.get(n as usize);
            let config = match &index {
                Some(idx) => idx.get(n).ok_or("Missing configuration")?.0,
                None => saved.unwrap().config.clone(),
            };
            let mut cells = BTreeMap::new();
            bytes = bytes
                .checked_sub(serde_json::to_vec(&config).unwrap().len() + 24)
                .ok_or(too_wide)?;
            for key in columns {
                let (intent, expected) = if let Some(product) = product {
                    product.cell(&config, key)
                } else {
                    (saved.unwrap().cells.get(key).copied().into(), None)
                };
                let size = expected
                    .map(|v| serde_json::to_vec(v).unwrap().len())
                    .unwrap_or(0);
                bytes = bytes.checked_sub(key.len() + 52 + size).ok_or(too_wide)?;
                cells.insert(
                    key.clone(),
                    ProductCell {
                        intent: Some(intent),
                        expected: expected.cloned(),
                    },
                );
            }
            rows.push(ProductRow { config, cells });
        }
        Ok(MatrixPage {
            revision: self.revision,
            matrix: self.matrix.clone(),
            columns: columns.clone(),
            total,
            offset,
            rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn definition() -> Definition {
        serde_json::from_value(json!({
            "dimensions":[{"key":"os","values":["linux","mac"]},{"key":"role","values":["user","admin"]}],
            "matrices":[{"key":"all","dimensions":["role","os"],"columns":["action:save","action:open"],
                "product":{"default":"off","overrides":[
                    {"config":{"os":"mac","role":"user"},"cells":{"action:save":{"intent":"required","expected":{"text":"Create a copy"}}}}
                ]}},
                {"key":"manual","dimensions":["role"],"columns":["action:save"],"variants":[
                    {"config":{"role":"admin"}},{"config":{"role":"user"},"cells":{"action:save":"off"}}
                ]}
            ]
        })).unwrap()
    }

    #[test]
    fn pages_return_effective_intent_and_expectation_on_only_the_requested_slice() {
        let def = definition();
        let focus = Labels::from([("os".into(), "mac".into()), ("role".into(), "user".into())]);
        let mut q = MatrixPageRequest {
            matrix: "all".into(),
            revision: 7,
            limit: 1,
            columns: vec!["action:save".into()],
            focus: Some(focus.clone()),
            ..Default::default()
        };
        let page = q.read(&def).unwrap();
        assert_eq!((page.total, page.offset, page.rows.len()), (4, 2, 1));
        assert_eq!(page.rows[0].config, focus);
        assert_eq!(page.rows[0].cells.len(), 1);
        let found = &page.rows[0].cells["action:save"];
        assert_eq!(found.intent, Some(ProductIntent::Required));
        assert_eq!(found.expected.as_ref().unwrap().text, "Create a copy");
        let (ordinal, row) = def.matrices[0].saved_row(&def, &focus).unwrap();
        assert_eq!(ordinal, 2);
        assert_eq!(row.cells["action:open"], CellIntent::Off);
        q.when.insert("os".into(), vec!["mac".into()]);
        let page = q.read(&def).unwrap();
        assert_eq!((page.total, page.offset), (2, 0));
        q.when.insert("os".into(), vec!["linux".into()]);
        assert!(q.read(&def).is_err());
    }

    #[test]
    fn handpicked_rows_preserve_display_order_and_decisions() {
        let def = definition();
        let mut q = MatrixPageRequest {
            matrix: "manual".into(),
            revision: 1,
            limit: 20,
            ..Default::default()
        };
        let rows = q.read(&def).unwrap().rows;
        assert_eq!(rows[0].config["role"], "admin");
        assert_eq!(
            rows[0].cells["action:save"].intent,
            Some(ProductIntent::Undecided)
        );
        assert_eq!(
            rows[1].cells["action:save"].intent,
            Some(ProductIntent::Off)
        );
        q.limit = 999;
        assert!(q.read(&def).is_err());
        q.limit = 1;
        q.columns = vec!["action:typo".into()];
        assert!(q.read(&def).is_err());
    }
}
