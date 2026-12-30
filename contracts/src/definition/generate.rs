//! Promote chosen rows to a product without enumerating the missing rows.
use super::{definition_limits as limits, *};
use std::collections::BTreeSet;

fn validate_values(key: &str, values: &[String], domain: &BTreeSet<&str>) -> Result<(), String> {
    let mut unique = BTreeSet::new();
    if values.is_empty()
        || values.len() > limits::DIMENSION_VALUES
        || values
            .iter()
            .any(|v| !unique.insert(v) || !domain.contains(v.as_str()))
    {
        return Err(format!("Invalid values for parameter '{key}'"));
    }
    Ok(())
}

/// Use the planner's coordinate order and profile semantics, including for
/// explicit picks. Validate draft domains before touching the definition.
pub fn supported_coordinates<'a>(
    def: &'a Definition,
    matrix: &SpecMatrix,
) -> Result<CoordinateIndex<'a>, String> {
    let mut domains = BTreeMap::new();
    for key in &matrix.dimensions {
        let domain = def
            .dimensions
            .iter()
            .find(|d| &d.key == key)
            .ok_or_else(|| format!("Unknown parameter '{key}'"))?;
        domains.insert(
            key,
            domain
                .values
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
        );
    }
    MatrixProfiles::new(&matrix.profiles)?;
    for filter in std::iter::once(&matrix.values).chain(matrix.profiles.iter().map(|p| &p.when)) {
        for (key, values) in filter {
            validate_values(
                key,
                values,
                domains.get(key).ok_or("Unused matrix parameter")?,
            )?;
        }
    }
    let mut builder = CoordinateBuilder::new(&def.dimensions)?;
    builder.product(0, matrix, &def.exclusions, &Filters::new())?;
    builder.finish()
}

/// Include every supported configuration. Existing picks keep even their
/// undecided cells. Added configurations inherit the requested default.
pub fn generate_product(
    def: &mut Definition,
    key: &str,
    default: Option<CellIntent>,
) -> Result<usize, String> {
    let i = def
        .matrices
        .iter()
        .position(|m| m.key == key)
        .ok_or("Unknown Spec Matrix")?;
    let matrix = &def.matrices[i];
    let index = supported_coordinates(def, matrix)?;
    if let Some(product) = &matrix.product {
        if product
            .overrides
            .keys()
            .any(|config| !index.contains(config))
        {
            return Err(
                "An override is outside the new matrix. Review it before changing the domain."
                    .into(),
            );
        }
        return Ok(0);
    }
    let total = index
        .total()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("Narrow the selection to count the new configurations")?;
    let mut product = MatrixProduct {
        default: default.into(),
        ..Default::default()
    };
    let mut remaining = limits::DEFINITION_BYTES;
    let mut seen = BTreeSet::new();
    let known: BTreeSet<_> = matrix.columns.iter().collect();
    for row in &matrix.variants {
        if !index.contains(&row.config)
            || !seen.insert(&row.config)
            || row.cells.keys().any(|c| !known.contains(c))
        {
            return Err(
                "Review existing configurations and columns before generating the product".into(),
            );
        }
        if default.is_none() {
            for (column, &intent) in &row.cells {
                product.set_intent(&row.config, column, Some(intent));
            }
        } else {
            for column in &matrix.columns {
                product.set_intent(&row.config, column, row.cells.get(column).copied());
            }
        }
        if let Some(cells) = product.overrides.get(&row.config) {
            let size = serde_json::to_vec(&(&row.config, cells))
                .map_err(|e| e.to_string())?
                .len();
            remaining = remaining
                .checked_sub(size)
                .ok_or("Overrides exceed 4 MiB. Choose a different default.")?;
        }
    }
    let added = total
        .checked_sub(matrix.variants.len())
        .ok_or("Too many existing configurations")?;
    let matrix = &mut def.matrices[i];
    matrix.variants.clear();
    matrix.product = Some(product);
    matrix.origin = Some(Origin::Manual);
    Ok(added)
}
