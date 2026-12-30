use super::*;
use crate::Definition;
use serde_json::json;

fn grid(n: usize) -> Definition {
    let dimensions = (0..n)
        .map(|i| Dimension {
            key: format!("d{i:02}"),
            values: (0..10).map(|i| format!("v{i}")).collect(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let matrix = SpecMatrix {
        key: "all".into(),
        dimensions: dimensions.iter().rev().map(|d| d.key.clone()).collect(),
        ..Default::default()
    };
    Definition {
        dimensions,
        matrices: vec![matrix],
        ..Default::default()
    }
}

fn index<'a>(def: &'a Definition, filters: &Filters) -> CoordinateIndex<'a> {
    let mut builder = CoordinateBuilder::new(&def.dimensions).unwrap();
    builder
        .product(0, &def.matrices[0], &def.exclusions, filters)
        .unwrap();
    builder.finish().unwrap()
}

#[test]
fn constant_depth_lookups_even_at_the_end_of_a_trillion_rows() {
    let def = grid(12);
    let index = index(&def, &Filters::new());
    assert_eq!(index.total(), Some(1_000_000_000_000));
    assert_eq!(index.nodes.len(), 13);
    assert_eq!(
        index.nodes.iter().map(|n| n.edges.len()).sum::<usize>(),
        120
    );
    for i in [0, 1, 345_123_686, 999_999_999_999] {
        let (config, sources) = index.get(i).unwrap();
        assert_eq!(sources, [0]);
        assert_eq!(index.position(&config), Some(i));
        assert_eq!(config["d11"], format!("v{}", i % 10));
    }
    assert!(index.get(1_000_000_000_000).is_none());
    let mut wrong = index.get(2).unwrap().0;
    wrong.remove("d04");
    assert!(index.position(&wrong).is_none());
}

#[test]
fn a_thousand_sparse_profiles_fit_without_copying_the_full_domains() {
    let mut def = grid(3);
    for axis in &mut def.dimensions {
        axis.values = (0..1024).map(|i| i.to_string()).collect();
    }
    def.matrices[0].profiles = (0..1024)
        .rev()
        .map(|i| crate::MatrixProfile {
            when: Filters::from([
                ("d00".into(), vec![i.to_string()]),
                ("d01".into(), vec![i.to_string()]),
                ("d02".into(), vec!["2".into(), "1".into()]),
            ]),
            ..Default::default()
        })
        .collect();
    let index = index(&def, &Filters::new());
    assert_eq!(index.total(), Some(2048));
    let (last, _) = index.get(2047).unwrap();
    assert_eq!(last["d00"], "1023");
    assert_eq!(last["d01"], "1023");
    assert_eq!(last["d02"], "2");
}

#[test]
fn exact_filtered_counts_survive_unrepresentable_unfiltered_sizes() {
    let def = grid(64);
    let broad = index(&def, &Filters::new());
    assert!(broad.total().is_none());
    assert_eq!(broad.get(100).unwrap().0["d61"], "v1");
    let filters = def
        .dimensions
        .iter()
        .skip(6)
        .map(|d| (d.key.clone(), vec!["v8".into()]))
        .collect();
    let selected = index(&def, &filters);
    assert_eq!(selected.total(), Some(1_000_000));
    let last = selected.get(999_999).unwrap().0;
    assert_eq!((&last["d05"][..], &last["d06"][..]), ("v9", "v8"));
    assert_eq!(selected.position(&last), Some(999_999));
}

#[test]
fn overlapping_profiles_filters_and_invalidity_match_direct_enumeration() {
    let mut def: Definition = serde_json::from_value(json!({
        "dimensions":[{"key":"role","values":["guest","user"]},{"key":"os","values":["linux","bsd","mac"]}],
        "matrices":[{"dimensions":["role","os"],"values":{"role":["user","guest"]},"profiles":[
            {"when":{"role":["guest"],"os":["mac","linux"]}},
            {"when":{"os":["linux","bsd"]}}
        ]}],
        "exclusions":[
            {"invalid":true,"when":{"os":["bsd"],"role":["guest"]}},
            {"invalid":false,"when":{"os":["mac"]}},
            {"invalid":true,"when":{"different":["x"]}}
        ]
    })).unwrap();
    for os in 0..8 {
        for roles in 0..4 {
            let values = |set: &[String], mask: usize| {
                set.iter()
                    .enumerate()
                    .filter(|(i, _)| (1 << i) & mask != 0)
                    .map(|(_, v)| v.clone())
                    .collect::<Vec<_>>()
            };
            let systems = values(&def.dimensions[1].values, os);
            let people = values(&def.dimensions[0].values, roles);
            let idx = index(
                &def,
                &Filters::from([
                    ("role".into(), people.clone()),
                    ("os".into(), systems.clone()),
                ]),
            );
            let mut n = 0;
            for system in &systems {
                for role in &people {
                    let config = Labels::from([
                        ("role".into(), role.clone()),
                        ("os".into(), system.clone()),
                    ]);
                    if (system == "mac" && role == "user") || (system == "bsd" && role == "guest") {
                        assert_eq!(idx.position(&config), None);
                    } else {
                        assert_eq!(idx.get(n), Some((config.clone(), &[0][..])));
                        assert_eq!(idx.position(&config), Some(n));
                        n += 1;
                    }
                }
            }
            assert_eq!(idx.total(), Some(n));
        }
    }
    def.exclusions.push(Exclusion {
        invalid: true,
        ..Default::default()
    });
    assert_eq!(index(&def, &Filters::new()).total(), Some(0));
}

#[test]
fn union_preserves_sources_even_when_one_configuration_is_a_prefix_of_another() {
    let def = grid(2);
    let mut builder = CoordinateBuilder::new(&def.dimensions).unwrap();
    let first = Labels::from([("d00".into(), "v0".into())]);
    let exact = Labels::from([("d00".into(), "v0".into()), ("d01".into(), "v9".into())]);
    builder
        .product(1, &def.matrices[0], &[], &Filters::new())
        .unwrap();
    builder.point(2, &first).unwrap();
    builder.point(3, &exact).unwrap();
    builder.point(4, &Labels::new()).unwrap();
    let idx = builder.finish().unwrap();
    assert_eq!(idx.total(), Some(102));
    assert_eq!(idx.get(0), Some((Labels::new(), &[4][..])));
    assert_eq!(idx.get(1), Some((first, &[2][..])));
    assert_eq!(idx.position(&exact), Some(11));
    assert_eq!(idx.get(11), Some((exact, &[1, 3][..])));
    assert_eq!(
        index(&grid(0), &Filters::new()).get(0),
        Some((Labels::new(), &[0][..]))
    );
}
