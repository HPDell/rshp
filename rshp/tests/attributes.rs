use std::path::PathBuf;

use rshp::{AttributeValue, VectorDataset};

#[test]
fn loads_feature_attributes_in_schema_order() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/attributes.geojson");
    let dataset = VectorDataset::open(path).unwrap();
    let layer = &dataset.layers[0];
    assert_eq!(layer.features.len(), 12);

    let feature = &layer.features[0];
    assert_eq!(
        feature
            .attributes
            .iter()
            .map(|attribute| attribute.name.as_str())
            .collect::<Vec<_>>(),
        ["name", "code", "score", "note", "tags"]
    );
    assert_eq!(
        feature.attributes[0].value,
        AttributeValue::Text("Alpha".into())
    );
    assert_eq!(feature.attributes[1].value, AttributeValue::Integer(7));
    assert_eq!(feature.attributes[2].value, AttributeValue::Real(3.5));
    assert_eq!(feature.attributes[3].value, AttributeValue::Null);
    assert_eq!(
        feature.attributes[4].value,
        AttributeValue::Text("a, b".into())
    );

    let second = &layer.features[1];
    assert_eq!(
        second.attributes[4].value,
        AttributeValue::Text("1, 2".into())
    );
}
