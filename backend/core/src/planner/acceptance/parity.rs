//! An independent, small enumeration to catch differences between the
//! compressed writer, page reader and planner on the same set of decisions.
use super::*;
use airstrike_model::{
    CellIntent, ConfigurationSlice, Coverage, Labels, MatrixPageRequest, MatrixVariant,
    ProductIntent,
};
use serde_json::json;

fn fixtures(mask: u8) -> (TargetDetail, TargetDetail) {
    let mut compact = documents();
    let d = &mut compact.definition;
    d.dimensions.push(
        serde_json::from_value(json!({
            "key":"format", "values":["text","pdf","html"]
        }))
        .unwrap(),
    );
    d.exclusions = serde_json::from_value(json!([{
        "key":"broken", "reason":"unsupported", "invalid":true,
        "when":{"platform":["linux"],"format":["pdf"],"role":["viewer"]}
    }]))
    .unwrap();
    d.matrices = serde_json::from_value(json!([{
        "key":"edit", "dimensions":["role","platform","format"],
        "columns":["action:save","action:reopen"], "values":{"format":["pdf","text"]},
        "profiles":[{"when":{"platform":["linux"]}},{"when":{"format":["text"]}},
                    {"when":{"role":["editor"]}}],
        "product":{"default":"off", "columns":{"action:reopen":{"intent":"required"}}}
    }]))
    .unwrap();
    let mut picked = compact.clone();
    let reference = &mut picked.definition.matrices[0];
    reference.product = None;
    let product = compact.definition.matrices[0].product.as_mut().unwrap();
    if mask & 1 != 0 {
        product.default = ProductIntent::Required;
    }
    // The format dimension comes first by key, in its shared value order.
    // All four text coordinates survive. PDF viewers are either unsupported
    // by the profiles (macOS) or explicitly invalid (Linux).
    for format in ["text", "pdf"] {
        for platform in ["linux", "macos"] {
            for role in ["editor", "viewer"] {
                if (format, role) == ("pdf", "viewer") {
                    continue;
                }
                let mut row = MatrixVariant {
                    config: Labels::from([
                        ("format".into(), format.into()),
                        ("role".into(), role.into()),
                        ("platform".into(), platform.into()),
                    ]),
                    ..Default::default()
                };
                for (i, key) in reference.columns.iter().enumerate() {
                    let n = reference.variants.len() + i * 3;
                    let intent = if mask & (1 << (n % 6)) != 0 {
                        Some(CellIntent::Required)
                    } else {
                        [Some(CellIntent::Off), None, Some(CellIntent::NotApplicable)][n % 3]
                    };
                    if let Some(value) = intent {
                        row.cells.insert(key.clone(), value);
                    }
                    product.set_intent(&row.config, key, intent);
                }
                reference.variants.push(row);
            }
        }
    }
    let bytes = serde_json::to_vec(&compact).unwrap();
    (serde_json::from_slice(&bytes).unwrap(), picked)
}

#[test]
fn every_subset_of_six_supported_coordinates_matches_explicit_rows() {
    for mask in 0..64 {
        let (compact, picked) = fixtures(mask);
        let mut query = MatrixPageRequest {
            matrix: "edit".into(),
            revision: 7,
            limit: 2,
            ..Default::default()
        };
        for offset in [0, 2, 4] {
            query.offset = offset;
            assert_eq!(
                query.read(&compact.definition).unwrap(),
                query.read(&picked.definition).unwrap(),
                "mask {mask}"
            );
        }
        query.offset = 0;
        query.when.insert("role".into(), vec!["viewer".into()]);
        query.columns.push("action:save".into());
        let page = query.read(&compact.definition).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page, query.read(&picked.definition).unwrap(), "mask {mask}");
        for scope in [
            LaunchScope::default(),
            LaunchScope {
                policy: Some(Coverage::Pairwise),
                ..Default::default()
            },
            LaunchScope {
                slice: Some(ConfigurationSlice { number: 2, rows: 2 }),
                ..Default::default()
            },
            LaunchScope {
                when: query.when.clone(),
                ..Default::default()
            },
        ] {
            let actual = compile(&compact, &scope).unwrap();
            let expected = compile(&picked, &scope).unwrap();
            assert!(!actual.truncated && !expected.truncated);
            assert_eq!(
                actual.configuration_range, expected.configuration_range,
                "mask {mask}"
            );
            assert_eq!(actual.obligations, expected.obligations, "mask {mask}");
            assert_eq!(actual.assignments, expected.assignments, "mask {mask}");
        }
    }
}
