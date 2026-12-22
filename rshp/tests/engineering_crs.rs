use gdal::{
    DriverManager,
    spatial_ref::SpatialRef,
    vector::{Geometry, LayerAccess, LayerOptions},
};
use rshp::{LoadOptions, VectorDataset};

const ENGINEERING_CRS: &str = r#"ENGCRS["Undefined Cartesian SRS with unknown unit",
    EDATUM["Unknown engineering datum"],
    CS[Cartesian,2],
        AXIS["x",unspecified,
            ORDER[1],
            LENGTHUNIT["unknown",0]],
        AXIS["y",unspecified,
            ORDER[2],
            LENGTHUNIT["unknown",0]]]"#;

#[test]
fn identical_engineering_crs_skips_projection() {
    let path = std::env::temp_dir().join(format!("rshp-engineering-{}.gpkg", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let spatial_ref = SpatialRef::from_wkt(ENGINEERING_CRS).unwrap();
    let driver = DriverManager::get_driver_by_name("GPKG").unwrap();
    let mut dataset = driver.create_vector_only(&path).unwrap();
    {
        let mut layer = dataset
            .create_layer(LayerOptions {
                name: "points",
                srs: Some(&spatial_ref),
                ..Default::default()
            })
            .unwrap();
        layer
            .create_feature(Geometry::from_wkt("POINT(511000 3362000)").unwrap())
            .unwrap();
    }
    drop(dataset);

    let source = VectorDataset::crs_info(&path, None).unwrap();
    assert_eq!(source.label, "Custom CRS");
    let loaded = VectorDataset::open_with_options(
        &path,
        LoadOptions {
            target_crs: source.definition.clone(),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    assert_eq!(loaded.feature_count, 1);
    assert_eq!(loaded.layers[0].features[0].bounds.min.x, 511000.0);
    assert_eq!(loaded.layers[0].features[0].bounds.min.y, 3362000.0);

    std::fs::remove_file(path).unwrap();
}

#[test]
fn engineering_target_preserves_projected_coordinates() {
    let path = std::env::temp_dir().join(format!(
        "rshp-engineering-target-{}.gpkg",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let spatial_ref = SpatialRef::from_epsg(4547).unwrap();
    let driver = DriverManager::get_driver_by_name("GPKG").unwrap();
    let mut dataset = driver.create_vector_only(&path).unwrap();
    {
        let mut layer = dataset
            .create_layer(LayerOptions {
                name: "points",
                srs: Some(&spatial_ref),
                ..Default::default()
            })
            .unwrap();
        layer
            .create_feature(Geometry::from_wkt("POINT(511000 3362000)").unwrap())
            .unwrap();
    }
    drop(dataset);

    let target_crs = SpatialRef::from_wkt(ENGINEERING_CRS)
        .unwrap()
        .to_wkt()
        .unwrap();
    let loaded = VectorDataset::open_with_options(
        &path,
        LoadOptions {
            target_crs: target_crs.clone(),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    assert_eq!(loaded.feature_count, 1);
    assert_eq!(loaded.target_crs, target_crs);
    assert_eq!(loaded.layers[0].features[0].bounds.min.x, 511000.0);
    assert_eq!(loaded.layers[0].features[0].bounds.min.y, 3362000.0);

    std::fs::remove_file(path).unwrap();
}
