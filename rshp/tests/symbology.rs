use std::{collections::BTreeMap, path::PathBuf};

use rshp::{
    VectorDataset,
    symbology::{Color, PointShape, Scale, SymbolValue},
};

fn dataset() -> VectorDataset {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/attributes.geojson");
    VectorDataset::open(path).unwrap()
}

#[test]
fn maps_continuous_classified_and_discrete_values() {
    let dataset = dataset();
    let feature = &dataset.layers[0].features[0];

    let size = Scale::continuous("code", [0.0, 10.0], [4.0, 20.0]);
    assert!((size.evaluate(feature).unwrap() - 15.2).abs() < 0.001);

    let colors = Scale::continuous(
        "code",
        [0.0, 10.0],
        [Color::new(0, 0, 255), Color::new(255, 0, 0)],
    )
    .evaluate(feature)
    .unwrap();
    assert_eq!(colors, Color::new(179, 0, 77));

    let classified = Scale::classified(
        "code",
        vec![0.0, 5.0, 10.0, 15.0],
        vec![PointShape::Circle, PointShape::Square, PointShape::Triangle],
        Some(PointShape::Star),
    );
    assert_eq!(classified.evaluate(feature), Some(PointShape::Square));

    let discrete = Scale::discrete(
        "name",
        BTreeMap::from([
            ("Alpha".into(), PointShape::Diamond),
            ("Station 2".into(), PointShape::Cross),
        ]),
        Some(PointShape::Circle),
    );
    assert_eq!(discrete.evaluate(feature), Some(PointShape::Diamond));
    assert_eq!(
        discrete.evaluate(&dataset.layers[0].features[1]),
        Some(PointShape::Cross)
    );
    assert_eq!(
        discrete.evaluate(&dataset.layers[0].features[2]),
        Some(PointShape::Circle)
    );

    let missing = SymbolValue::Mapped(Scale::continuous("missing", [0.0, 1.0], [1.0, 2.0]));
    assert_eq!(missing.evaluate(feature, 9.0), 9.0);
}

#[test]
fn continuous_curve_supports_piecewise_linear_stops() {
    let dataset = dataset();
    let feature = &dataset.layers[0].features[0];
    let scale = Scale::continuous_with_curve(
        "code",
        [0.0, 14.0],
        [0.0, 100.0],
        vec![(0.0, 0.0), (0.5, 0.9), (1.0, 1.0)],
    );
    assert!((scale.evaluate(feature).unwrap() - 90.0).abs() < 0.001);
}
