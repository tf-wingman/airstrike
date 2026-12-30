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
    pub fn totals(&self, def: &Definition) -> Result<MatrixTotals, String> {
        if let Some(product) = &self.product {
            let index = self.product_index(def, &Filters::new())?;
            MatrixTotals::product(product, &index, &self.columns)
        } else {
            Ok(MatrixTotals::explicit(self.variants.iter(), &self.columns))
        }
    }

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

impl MatrixTotals {
    /// Keep JSON counts exact when read as JavaScript numbers.
    pub fn fits_json_numbers(&self, columns: usize) -> bool {
        self.rows.saturating_mul(columns.max(1) as u64) < (1 << 53)
    }

    fn count(&mut self, intent: ProductIntent) -> &mut u64 {
        match intent {
            ProductIntent::Required => &mut self.required,
            ProductIntent::Off => &mut self.off,
            ProductIntent::NotApplicable => &mut self.not_applicable,
            ProductIntent::Undecided => &mut self.undecided,
        }
    }

    /// Count a whole filtered product by column, then move one count for
    /// each matching override. No generated rows enter the calculation.
    pub fn product(
        product: &MatrixProduct,
        index: &CoordinateIndex<'_>,
        columns: &[String],
    ) -> Result<Self, String> {
        let rows = index
            .total()
            .ok_or("Narrow the matrix to count its configurations")?;
        let mut totals = Self {
            rows,
            ..Default::default()
        };
        let selected: BTreeSet<_> = columns.iter().collect();
        for column in &selected {
            let n = totals.count(product.column_intent(column));
            *n = n
                .checked_add(rows)
                .ok_or("Narrow the matrix to count its cells")?;
        }
        for (config, cells) in &product.overrides {
            if !index.contains(config) {
                continue;
            }
            for (key, local) in cells {
                if let Some(intent) = local.intent
                    && selected.contains(key)
                {
                    *totals.count(product.column_intent(key)) -= 1;
                    let n = totals.count(intent);
                    *n = n
                        .checked_add(1)
                        .ok_or("Narrow the matrix to count its cells")?;
                }
            }
        }
        Ok(totals)
    }

    fn explicit<'a>(rows: impl Iterator<Item = &'a MatrixVariant>, columns: &[String]) -> Self {
        let mut totals = Self::default();
        let selected: BTreeSet<_> = columns.iter().collect();
        for row in rows {
            totals.rows += 1;
            totals.undecided += selected.len() as u64;
            for (key, intent) in &row.cells {
                if selected.contains(key) {
                    totals.undecided -= 1;
                    *totals.count(Some(*intent).into()) += 1;
                }
            }
        }
        totals
    }
}

impl MatrixPageRequest {
    /// For a pinned definition. Route handlers load the given revision before
    /// invoking this method. Any focus is resolved after applying all filters.
    pub fn read(&self, def: &Definition) -> Result<MatrixPage, String> {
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
        let totals = match (product, &index) {
            (Some(p), Some(idx)) => MatrixTotals::product(p, idx, columns)?,
            _ => MatrixTotals::explicit(explicit.iter().copied(), columns),
        };
        let total = totals.rows;
        if !totals.fits_json_numbers(columns.len()) {
            return Err("Narrow the matrix filters to get exact page and cell counts".into());
        }
        // Launch covers every column and coordinate even when the sheet is
        // filtered. Count sparse exceptions, reusing the index where possible.
        let matrix_totals = if !self.when.is_empty() {
            matrix.totals(def).ok()
        } else if columns.len() == matrix.columns.len() {
            Some(totals.clone())
        } else if let (Some(p), Some(idx)) = (product, &index) {
            MatrixTotals::product(p, idx, &matrix.columns).ok()
        } else {
            Some(MatrixTotals::explicit(
                matrix.variants.iter(),
                &matrix.columns,
            ))
        }
        .filter(|counts| counts.fits_json_numbers(matrix.columns.len()));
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
        let mut page = MatrixPage {
            revision: self.revision,
            matrix: self.matrix.clone(),
            columns: columns.clone(),
            total,
            totals,
            matrix_totals,
            offset,
            rows: Vec::new(),
        };
        // A wide header repeats every column key. Charge the whole envelope
        // before cloning inherited expectations into the response.
        let too_wide = "This page exceeds 4 MiB. Request fewer rows or columns.";
        let mut bytes = (4 * 1024 * 1024usize)
            .checked_sub(serde_json::to_vec(&page).unwrap().len())
            .ok_or(too_wide)?;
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
            page.rows.push(ProductRow { config, cells });
        }
        Ok(page)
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
        assert_eq!((page.totals.required, page.totals.off), (1, 3));
        assert_eq!(page.matrix_totals.unwrap().off, 7);
        assert_eq!(def.matrices[0].totals(&def).unwrap().off, 7);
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
        assert_eq!((page.totals.required, page.totals.off), (1, 1));
        q.when.insert("os".into(), vec!["linux".into()]);
        assert!(q.read(&def).is_err());
        q.focus = None;
        let filtered = q.read(&def).unwrap();
        assert_eq!((filtered.totals.off, filtered.totals.required), (2, 0));
        let full = filtered.matrix_totals.unwrap();
        assert_eq!((full.rows, full.required, full.off), (4, 1, 7));
    }

    #[test]
    fn a_filtered_page_does_not_round_an_unrepresentable_matrix_total() {
        let mut def = definition();
        let mut q = MatrixPageRequest {
            matrix: "all".into(),
            revision: 1,
            limit: 1,
            ..Default::default()
        };
        def.matrices[0].product.as_mut().unwrap().overrides.clear();
        for i in 0..8 {
            let key = format!("extra{i}");
            let mut axis = def.dimensions[0].clone();
            axis.key = key.clone();
            axis.values = (0..100).map(|v| v.to_string()).collect();
            def.dimensions.push(axis);
            def.matrices[0].dimensions.push(key.clone());
            q.when.insert(key, vec!["1".into()]);
        }
        let page = q.read(&def).unwrap();
        assert_eq!(page.totals.rows, 4);
        assert!(page.matrix_totals.is_none());
    }

    #[test]
    fn response_budget_includes_column_headers_and_repeated_inherited_text() {
        let mut def = definition();
        let m = &mut def.matrices[0];
        let product = m.product.as_mut().unwrap();
        product.overrides.clear();
        m.columns = (0..1024).map(|i| format!("action:{i:064}")).collect();
        for column in &m.columns {
            product.columns.insert(
                column.clone(),
                ProductCell {
                    expected: Some(CellExpectation {
                        text: "x".repeat(1910),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
        }
        let mut q = MatrixPageRequest {
            matrix: m.key.clone(),
            revision: 1,
            limit: 2,
            ..Default::default()
        };
        assert!(q.read(&def).unwrap_err().contains("4 MiB"));
        q.limit = 1;
        assert_eq!(q.read(&def).unwrap().rows[0].cells.len(), 1024);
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
        let page = q.read(&def).unwrap();
        assert_eq!((page.totals.off, page.totals.undecided), (1, 1));
        let rows = page.rows;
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
