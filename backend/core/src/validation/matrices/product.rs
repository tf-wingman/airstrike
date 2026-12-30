//! Check sparse declarations against the same domain the planner will read.
use super::*;
use airstrike_model::{MatrixProduct, ProductCell};

pub(super) fn check(
    def: &Definition,
    matrix: &SpecMatrix,
    product: &MatrixProduct,
    columns: &BTreeSet<&str>,
    behaviors: &BTreeMap<&str, &Behavior>,
) -> Result<(), String> {
    if !matrix.variants.is_empty() {
        return Err("Choose a Cartesian product or explicit configurations, never both".into());
    }
    if product.overrides.len() > limits::MATRIX_VARIANTS {
        return Err("Too many override configurations".into());
    }
    let check_cell = |key: &str, cell: &ProductCell| {
        if !columns.contains(key) {
            return Err(format!("Unknown product column '{key}'"));
        }
        if cell.intent.is_none() && cell.expected.is_none() {
            return Err(format!("Empty override for '{key}'"));
        }
        let Some(expected) = &cell.expected else {
            return Ok(());
        };
        if expected.text.trim().is_empty() && expected.behaviors.is_empty() {
            return Err(format!("Specify an expectation or a behavior for '{key}'"));
        }
        let mut seen = BTreeSet::new();
        for name in &expected.behaviors {
            let rule = behaviors
                .get(name.as_str())
                .ok_or_else(|| format!("Unknown expected behavior '{name}'"))?;
            if !seen.insert(name) {
                return Err(format!("Repeated expected behavior '{name}'"));
            }
            if key.strip_prefix("action:") != Some(&rule.action)
                && key.strip_prefix("behavior:") != Some(&rule.key)
            {
                return Err(format!(
                    "Expected behavior '{name}' does not belong to '{key}'"
                ));
            }
        }
        Ok(())
    };
    for (key, cell) in &product.columns {
        check_cell(key, cell)?;
    }
    if !product.overrides.is_empty() {
        let index = matrix.product_index(def, &Default::default())?;
        for (config, cells) in &product.overrides {
            if cells.is_empty() || !index.contains(config) {
                return Err("An override needs cells and an exact supported configuration".into());
            }
            for (key, cell) in cells {
                check_cell(key, cell)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::validation::validate;
    use airstrike_model::Definition;
    use serde_json::json;

    #[test]
    fn a_product_accepts_only_precise_supported_overrides_and_local_references() {
        let base = json!({
            "dimensions":[{"key":"os","values":["linux","mac","bsd","win"]}],
            "actions":[{"key":"save"},{"key":"open"}],
            "behaviors":[{"key":"opened","action":"open","check":{"value":"0"}}],
            "exclusions":[{"key":"bad","invalid":true,"when":{"os":["mac"]},"reason":"unsupported"}],
            "matrices":[{"key":"sheet","dimensions":["os"],"values":{"os":["linux","mac","bsd"]},
                "profiles":[{"when":{"os":["linux","mac","win"]}}],
                "columns":["action:save"],"product":{"default":"off","overrides":[
                    {"config":{"os":"linux"},"cells":{"action:save":{"intent":"required"}}}
                ]}}]
        });
        let check = |value| validate(&serde_json::from_value::<Definition>(value).unwrap());
        check(base.clone()).unwrap();
        for config in [
            json!({}),
            json!({"os":"mac"}),
            json!({"os":"win"}),
            json!({"os":"bsd"}),
            json!({"os":"linux","extra":"oops"}),
        ] {
            let mut wire = base.clone();
            wire["matrices"][0]["product"]["overrides"][0]["config"] = config;
            assert!(check(wire).unwrap_err().contains("supported configuration"));
        }
        for cells in [
            json!({}),
            json!({"action:open":{"intent":"off"}}),
            json!({"action:save":{}}),
            json!({"action:save":{"expected":{"text":" "}}}),
            json!({"action:save":{"expected":{"behaviors":["opened"]}}}),
            json!({"action:save":{"expected":{"behaviors":["unknown"]}}}),
        ] {
            let mut wire = base.clone();
            wire["matrices"][0]["product"]["overrides"][0]["cells"] = cells;
            assert!(check(wire).is_err());
        }
        let mut wire = base.clone();
        wire["matrices"][0]["variants"] = json!([{"config":{"os":"linux"}}]);
        assert!(check(wire).unwrap_err().contains("never both"));
        let mut wire = base;
        wire["matrices"][0]["product"] = json!(null);
        assert!(serde_json::from_value::<Definition>(wire).is_err());
    }
}
