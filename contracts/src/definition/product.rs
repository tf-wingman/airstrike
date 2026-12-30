//! A Cartesian product stores defaults and differences, never generated rows.
//! On the wire coordinates are named maps, so reordering axes cannot retarget
//! an exception. Internally both lookups are ordered and logarithmic.

use super::{
    CellExpectation, CellIntent, Labels, MatrixProduct, ProductCell, ProductIntent, ProductRow,
    decode, definition_limits::MATRIX_VARIANTS,
};
use serde::{Deserializer, Serialize, Serializer, de::Error};
use std::collections::BTreeMap;

type Overrides = BTreeMap<Labels, BTreeMap<String, ProductCell>>;

pub(super) fn read<'de, D: Deserializer<'de>>(input: D) -> Result<Overrides, D::Error> {
    let rows = decode::list::<_, ProductRow, MATRIX_VARIANTS>(input)?;
    let mut result = Overrides::new();
    for row in rows {
        if result.insert(row.config, row.cells).is_some() {
            return Err(D::Error::custom("Repeated matrix override configuration"));
        }
    }
    Ok(result)
}

pub(super) fn write<S: Serializer>(rows: &Overrides, output: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Row<'a> {
        config: &'a Labels,
        cells: &'a BTreeMap<String, ProductCell>,
    }
    output.collect_seq(rows.iter().map(|(config, cells)| Row { config, cells }))
}

impl From<Option<CellIntent>> for ProductIntent {
    fn from(value: Option<CellIntent>) -> Self {
        match value {
            None => Self::Undecided,
            Some(CellIntent::Off) => Self::Off,
            Some(CellIntent::Required) => Self::Required,
            Some(CellIntent::NotApplicable) => Self::NotApplicable,
        }
    }
}

impl From<ProductIntent> for Option<CellIntent> {
    fn from(value: ProductIntent) -> Self {
        match value {
            ProductIntent::Undecided => None,
            ProductIntent::Off => Some(CellIntent::Off),
            ProductIntent::Required => Some(CellIntent::Required),
            ProductIntent::NotApplicable => Some(CellIntent::NotApplicable),
        }
    }
}

impl MatrixProduct {
    pub fn column_intent(&self, column: &str) -> ProductIntent {
        self.columns
            .get(column)
            .and_then(|c| c.intent)
            .unwrap_or(self.default)
    }

    /// Absence of a local property inherits just that property. In particular
    /// an untick never destroys a custom expectation or changes another row.
    pub fn cell(&self, config: &Labels, column: &str) -> (ProductIntent, Option<&CellExpectation>) {
        let local = self
            .overrides
            .get(config)
            .and_then(|cells| cells.get(column));
        let default = self.columns.get(column);
        let intent = local
            .and_then(|c| c.intent)
            .or_else(|| default.and_then(|c| c.intent))
            .unwrap_or(self.default);
        let expected = local
            .and_then(|c| c.expected.as_ref())
            .or_else(|| default.and_then(|c| c.expected.as_ref()));
        (intent, expected)
    }

    /// Replace the local properties of one already validated coordinate.
    /// Setting a property back to its inherited value removes its override.
    pub fn set_cell(&mut self, config: &Labels, column: &str, mut local: ProductCell) {
        if local.intent == Some(self.column_intent(column)) {
            local.intent = None;
        }
        if local.expected.as_ref() == self.columns.get(column).and_then(|c| c.expected.as_ref()) {
            local.expected = None;
        }
        if local == ProductCell::default() {
            if let Some(cells) = self.overrides.get_mut(config) {
                cells.remove(column);
                if cells.is_empty() {
                    self.overrides.remove(config);
                }
            }
        } else {
            self.overrides
                .entry(config.clone())
                .or_default()
                .insert(column.into(), local);
        }
    }

    pub fn set_intent(&mut self, config: &Labels, column: &str, intent: Option<CellIntent>) {
        let mut local = self
            .overrides
            .get(config)
            .and_then(|cells| cells.get(column))
            .cloned()
            .unwrap_or_default();
        local.intent = Some(intent.into());
        self.set_cell(config, column, local);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_str, from_value, json};

    #[test]
    fn defaults_and_overrides_are_independent_and_sparse() {
        let mut product: MatrixProduct = from_value(json!({
            "default":"required",
            "columns":{"action:open":{"intent":"off","expected":{"text":"Read only"}}}
        }))
        .unwrap();
        let linux = Labels::from([("os".into(), "Linux".into())]);
        let col = "action:open";
        assert_eq!(
            product.cell(&linux, "action:save"),
            (ProductIntent::Required, None)
        );
        assert_eq!(product.cell(&linux, col).0, ProductIntent::Off);
        product.set_intent(&linux, col, None);
        assert_eq!(product.cell(&linux, col).0, ProductIntent::Undecided);
        assert_eq!(product.cell(&linux, col).1.unwrap().text, "Read only");
        product.set_cell(
            &linux,
            col,
            from_value(json!({"expected":{"text":"Writable"}})).unwrap(),
        );
        product.set_intent(&linux, col, Some(CellIntent::Required));
        product.set_intent(&linux, col, Some(CellIntent::Off));
        assert_eq!(product.cell(&linux, col).1.unwrap().text, "Writable");
        assert_eq!(product.overrides[&linux][col].intent, None);
        product.set_cell(&linux, col, product.columns[col].clone());
        assert!(product.overrides.is_empty());
        assert!(json!(product).get("overrides").is_none());
    }

    #[test]
    fn product_normalizes_config_and_row_order_and_round_trips() {
        let mut wire = json!({"default":"off","overrides":[
            {"config":{"role":"guest","os":"Z"},"cells":{"action:save":{"intent":"required"}}},
            {"config":{"role":"guest","os":"A"},"cells":{"action:save":{"intent":"required","expected":{"text":"Refuse", "behaviors":["deny"]}}}}
        ]});
        let product: MatrixProduct = from_value(wire.clone()).unwrap();
        wire["overrides"].as_array_mut().unwrap().reverse();
        assert_eq!(json!(product), wire);
        assert_eq!(from_value::<MatrixProduct>(wire).unwrap(), product);
    }

    #[test]
    fn malformed_and_duplicate_decisions_never_silently_replace_a_cell() {
        for raw in [
            r#"{}"#,
            r#"{"default":"on"}"#,
            r#"{"default":"off","overrides":{}}"#,
            r#"{"default":"off","columns":{"a":{},"a":{}}}"#,
            r#"{"default":"off","columns":{"a":{"ticked":true}}}"#,
            r#"{"default":"off","overrides":[{"config":{"x":"a","x":"b"},"cells":{}}]}"#,
            r#"{"default":"off","overrides":[{"config":{},"cells":{"a":{},"a":{}}}]}"#,
            r#"{"default":"off","overrides":[{"config":{"x":"a","y":"b"},"cells":{}},{"config":{"y":"b","x":"a"},"cells":{}}]}"#,
        ] {
            assert!(from_str::<MatrixProduct>(raw).is_err(), "{raw}");
        }
    }
}
