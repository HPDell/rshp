use std::path::PathBuf;

use gpui_kit::TestAppContext;
use rshp::{
    GroupUpdate, LayerTree, LayerTreeError, LayerTreeNode, MapView, VectorDataset, VectorLayer,
};

fn demo_dataset() -> VectorDataset {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/demo.geojson");
    VectorDataset::open(path).unwrap()
}

fn named_layer(layer: &VectorLayer, name: &str) -> VectorLayer {
    let mut layer = layer.clone();
    layer.name = name.into();
    layer
}

#[test]
fn tree_crud_relations_and_visibility() {
    let mut tree = LayerTree::from_dataset(demo_dataset());
    let root = tree.root();
    let first = tree.layers().next().unwrap().id;
    let source = tree.layer(first).unwrap().clone();
    let group = tree.add_group(root, "Transport").unwrap();
    let other = tree.add_group(root, "Other").unwrap();

    tree.update_group(
        group,
        GroupUpdate {
            name: Some("Updated transport".into()),
            visible: None,
        },
    )
    .unwrap();
    assert_eq!(tree.group(group).unwrap().name, "Updated transport");

    tree.attach(root, LayerTreeNode::Layer(first)).unwrap();
    tree.attach(group, LayerTreeNode::Layer(first)).unwrap();
    assert_eq!(tree.parent(LayerTreeNode::Layer(first)), Some(group));

    let second = tree
        .add_layer(group, named_layer(&source, "Second"))
        .unwrap();
    let nested = tree.add_group(group, "Nested").unwrap();
    tree.attach(other, LayerTreeNode::Group(nested)).unwrap();
    assert_eq!(tree.parent(LayerTreeNode::Group(nested)), Some(other));
    assert_eq!(
        tree.attach(nested, LayerTreeNode::Group(other)),
        Err(LayerTreeError::Cycle)
    );

    tree.set_group_visible(group, false).unwrap();
    assert!(tree.visible_layers().is_empty());
    assert_eq!(tree.visible_bounds(), None);
    tree.set_group_visible(group, true).unwrap();
    tree.set_layer_visible(first, false).unwrap();
    assert_eq!(tree.visible_layers().len(), 1);
    assert_eq!(tree.visible_layers()[0].name, "Second");

    tree.detach(LayerTreeNode::Layer(first)).unwrap();
    assert_eq!(tree.parent(LayerTreeNode::Layer(first)), None);
    assert!(tree.layer(first).is_some());
    tree.attach(nested, LayerTreeNode::Layer(first)).unwrap();
    tree.set_layer_visible(first, true).unwrap();
    assert_eq!(tree.visible_layers().len(), 2);

    let mut replacement = source.clone();
    replacement.name = "Replacement".into();
    tree.update_layer(second, replacement).unwrap();
    assert_eq!(tree.layer(second).unwrap().name, "Replacement");

    tree.remove_group(nested).unwrap();
    assert_eq!(
        tree.detach(LayerTreeNode::Layer(first)),
        Err(LayerTreeError::UnknownLayer(first))
    );
    tree.remove_layer(second).unwrap();
    tree.remove_group(group).unwrap();
    tree.remove_group(other).unwrap();
    assert_eq!(tree.layers().count(), 0);
    assert_eq!(tree.remove_group(root), Err(LayerTreeError::RootGroup));
}

#[test]
fn tree_reprojects_all_layers_and_preserves_source_crs() {
    let dataset = demo_dataset();
    let original_bounds = dataset.bounds;
    let source = dataset.layers[0].source_crs.clone();
    let mut tree = LayerTree::from_dataset(dataset);

    tree.reproject("EPSG:4326").unwrap();
    let geographic = tree.visible_bounds().unwrap();
    assert!(geographic.min.x > 120.0 && geographic.min.x < 121.0);
    assert!(geographic.min.y > 30.0 && geographic.min.y < 31.0);
    assert_eq!(tree.metadata().unwrap().target_crs, "EPSG:4326");
    assert_eq!(tree.layers().next().unwrap().data.source_crs, source);

    tree.reproject("EPSG:3857").unwrap();
    let projected = tree.visible_bounds().unwrap();
    assert!((projected.min.x - original_bounds.min.x).abs() < 0.001);
    assert!((projected.min.y - original_bounds.min.y).abs() < 0.001);
}

#[gpui_kit::test]
fn component_tree_interfaces(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| MapView::new(demo_dataset()));
    view.update(cx, |map, cx| {
        let root = map.tree().root();
        let layer = map.tree().layers().next().unwrap().id;
        let source = map.layer(layer).unwrap().clone();
        let group = map.add_group(root, "Group", cx).unwrap();
        map.attach_layer(group, layer, cx).unwrap();
        assert_eq!(map.tree().parent(LayerTreeNode::Layer(layer)), Some(group));

        map.set_group_visible(group, false, cx).unwrap();
        assert!(map.tree().visible_layers().is_empty());
        map.set_group_visible(group, true, cx).unwrap();
        map.set_layer_visible(layer, false, cx).unwrap();
        assert!(map.tree().visible_layers().is_empty());
        map.set_layer_visible(layer, true, cx).unwrap();

        map.detach_layer(layer, cx).unwrap();
        assert!(map.tree().visible_layers().is_empty());
        map.attach_layer(group, layer, cx).unwrap();
        assert_eq!(map.tree().visible_layers().len(), 1);

        map.update_layer(layer, named_layer(&source, "Updated"), cx)
            .unwrap();
        assert_eq!(map.layer(layer).unwrap().name, "Updated");
        let second = map.add_layer(group, source, cx).unwrap();
        assert_eq!(map.tree().visible_layers().len(), 2);
        map.remove_layer(second, cx).unwrap();
        assert!(map.layer(second).is_none());

        map.detach_group(group, cx).unwrap();
        assert!(map.tree().visible_layers().is_empty());
        map.attach_group(root, group, cx).unwrap();
        assert_eq!(map.tree().visible_layers().len(), 1);
        map.update_group(
            group,
            GroupUpdate {
                name: Some("Renamed".into()),
                visible: Some(false),
            },
            cx,
        )
        .unwrap();
        assert_eq!(map.group(group).unwrap().name, "Renamed");
        assert!(map.tree().visible_layers().is_empty());
        map.remove_group(group, cx).unwrap();
        assert!(map.layer(layer).is_none());

        let replacement = LayerTree::new("Replacement");
        map.set_tree(replacement, cx);
        assert_eq!(
            map.tree().group(map.tree().root()).unwrap().name,
            "Replacement"
        );
        assert_eq!(map.tree().feature_count(), 0);
    });
}
