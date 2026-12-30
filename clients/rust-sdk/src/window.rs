//! A bounded presentation of a locally available product. Native clients
//! resolve expectations from the source only when a cell is inspected.
use crate::model::{Definition, Filters, MatrixTotals, SpecMatrix};

#[derive(Debug)]
pub struct ProductWindow {
    /// View only. Save edits against the source by configuration and column.
    pub table: SpecMatrix,
    pub totals: MatrixTotals,
    pub offset: usize,
    pub limit: usize,
}

impl ProductWindow {
    pub fn read(def: &Definition, matrix: &SpecMatrix, row: usize) -> Result<Self, String> {
        let product = matrix.product.as_ref().ok_or("Expected a matrix product")?;
        let index = matrix.product_index(def, &Filters::new())?;
        let totals = MatrixTotals::product(product, &index, &matrix.columns)?;
        let total = usize::try_from(totals.rows).map_err(|_| "Too many rows for this client")?;
        let limit = (16_384 / matrix.columns.len().max(1)).clamp(1, 64);
        let offset = row.min(total.saturating_sub(1)) / limit * limit;
        let mut table = SpecMatrix {
            key: matrix.key.clone(),
            name: matrix.name.clone(),
            description: matrix.description.clone(),
            dimensions: matrix.dimensions.clone(),
            columns: matrix.columns.clone(),
            origin: matrix.origin,
            ..Default::default()
        };
        for n in offset..total.min(offset.saturating_add(limit)) {
            let config = index.get(n as u64).ok_or("Missing matrix row")?.0;
            table.variants.push(product.variant(config, &table.columns));
        }
        Ok(Self {
            table,
            totals,
            offset,
            limit,
        })
    }

    pub fn next(&self) -> Option<usize> {
        let end = self.offset + self.table.variants.len();
        ((end as u64) < self.totals.rows).then_some(end)
    }

    pub fn previous(&self) -> Option<usize> {
        self.offset.checked_sub(self.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CellIntent;

    #[test]
    fn seek_and_clamp_without_copying_the_product_or_losing_decisions() {
        let values = (0..101).map(|n| n.to_string()).collect::<Vec<_>>();
        let def: Definition = serde_json::from_value(serde_json::json!({
            "dimensions":[{"key":"x","values":values},{"key":"y","values":values},{"key":"z","values":values}],
            "matrices":[{"key":"large","dimensions":["z","x","y"],"columns":["action:check"],
                "product":{"default":"required","overrides":[
                    {"config":{"x":"100","y":"100","z":"100"},"cells":{"action:check":{"intent":"off"}}}
                ]}}]
        })).unwrap();
        let matrix = &def.matrices[0];
        let last = ProductWindow::read(&def, matrix, usize::MAX).unwrap();
        assert_eq!(last.totals.rows, 1_030_301);
        assert_eq!(last.totals.required, 1_030_300);
        assert_eq!(last.next(), None);
        assert_eq!(last.table.variants.len(), 1_030_301 - last.offset);
        assert!(last.table.product.is_none());
        assert_eq!(
            last.table.variants.last().unwrap().cells["action:check"],
            CellIntent::Off
        );
        let previous = ProductWindow::read(&def, matrix, last.previous().unwrap()).unwrap();
        assert_eq!(previous.next(), Some(last.offset));
        assert_eq!(previous.table.variants.len(), 64);
        assert!(matrix.variants.is_empty());
    }
}
