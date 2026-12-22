use std::path::{Path, PathBuf};

use gdal::{
    Dataset,
    spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef},
    vector::LayerAccess,
};
use geo_types::{Coord, Geometry, LineString, Point};
use geos::Geom;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MapError {
    #[error("GDAL error: {0}")]
    Gdal(#[from] gdal::errors::GdalError),
    #[error("GEOS error: {0}")]
    Geos(#[from] geos::Error),
    #[error("PROJ error: {0}")]
    Proj(#[from] proj::ProjError),
    #[error("PROJ setup error: {0}")]
    ProjCreate(#[from] proj::ProjCreateError),
    #[error("layer '{layer}' has no spatial reference; set LoadOptions::source_crs")]
    MissingCrs { layer: String },
    #[error("invalid geometry in layer '{layer}': {reason}")]
    InvalidGeometry { layer: String, reason: String },
    #[error("PROJ produced a non-finite coordinate")]
    NonFiniteCoordinate,
    #[error("the dataset contains no vector layers")]
    NoLayers,
    #[error("the dataset contains no drawable features")]
    EmptyDataset,
    #[error("the layer tree has layers but no current coordinate reference system")]
    MissingTargetCrs,
}

#[derive(Clone, Debug)]
pub struct LoadOptions {
    pub target_crs: String,
    pub source_crs: Option<String>,
    pub repair_invalid: bool,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            target_crs: "EPSG:3857".into(),
            source_crs: None,
            repair_invalid: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapBounds {
    pub min: Coord<f64>,
    pub max: Coord<f64>,
}

impl MapBounds {
    pub fn new(coordinate: Coord<f64>) -> Self {
        Self {
            min: coordinate,
            max: coordinate,
        }
    }

    pub fn center(self) -> Coord<f64> {
        Coord {
            x: (self.min.x + self.max.x) / 2.0,
            y: (self.min.y + self.max.y) / 2.0,
        }
    }

    pub fn include(&mut self, coordinate: Coord<f64>) {
        if !coordinate.x.is_finite() || !coordinate.y.is_finite() {
            return;
        }
        self.min.x = self.min.x.min(coordinate.x);
        self.min.y = self.min.y.min(coordinate.y);
        self.max.x = self.max.x.max(coordinate.x);
        self.max.y = self.max.y.max(coordinate.y);
    }

    pub fn union(&mut self, other: Self) {
        self.include(other.min);
        self.include(other.max);
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
    }

    fn from_geometry(geometry: &Geometry<f64>) -> Option<Self> {
        let mut bounds: Option<Self> = None;
        visit_coordinates(geometry, &mut |coordinate| {
            if !coordinate.x.is_finite() || !coordinate.y.is_finite() {
                return;
            }
            match &mut bounds {
                Some(bounds) => bounds.include(coordinate),
                None => bounds = Some(Self::new(coordinate)),
            }
        });
        bounds
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttributeValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
}

impl std::fmt::Display for AttributeValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Null => formatter.write_str("NULL"),
            Self::Integer(value) => value.fmt(formatter),
            Self::Real(value) => value.fmt(formatter),
            Self::Text(value) => formatter.write_str(value),
        }
    }
}

impl From<Option<gdal::vector::FieldValue>> for AttributeValue {
    fn from(value: Option<gdal::vector::FieldValue>) -> Self {
        use gdal::vector::FieldValue;

        match value {
            None => Self::Null,
            Some(FieldValue::IntegerValue(value)) => Self::Integer(value.into()),
            Some(FieldValue::Integer64Value(value)) => Self::Integer(value),
            Some(FieldValue::RealValue(value)) => Self::Real(value),
            Some(FieldValue::StringValue(value)) => Self::Text(value),
            Some(FieldValue::IntegerListValue(values)) => Self::Text(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Some(FieldValue::Integer64ListValue(values)) => Self::Text(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Some(FieldValue::RealListValue(values)) => Self::Text(
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Some(FieldValue::StringListValue(values)) => Self::Text(values.join(", ")),
            Some(FieldValue::DateValue(value)) => Self::Text(value.to_string()),
            Some(FieldValue::DateTimeValue(value)) => Self::Text(value.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub value: AttributeValue,
}

#[derive(Clone, Debug)]
pub struct Feature {
    pub id: Option<u64>,
    pub geometry: Geometry<f64>,
    pub bounds: MapBounds,
    pub attributes: Vec<Attribute>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrsInfo {
    pub definition: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct VectorLayer {
    pub name: String,
    pub features: Vec<Feature>,
    pub source_crs: CrsInfo,
}

impl VectorLayer {
    pub fn reproject(&mut self, from_crs: &str, to_crs: &str) -> Result<(), MapError> {
        if from_crs == to_crs {
            return Ok(());
        }
        let transformer = coordinate_transformer(from_crs, to_crs)?;
        for feature in &mut self.features {
            if let Some(transformer) = &transformer {
                transform_geometry(&mut feature.geometry, transformer)?;
            }
            feature.bounds =
                MapBounds::from_geometry(&feature.geometry).ok_or(MapError::EmptyDataset)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct VectorDataset {
    pub path: PathBuf,
    pub target_crs: String,
    pub layers: Vec<VectorLayer>,
    pub bounds: MapBounds,
    pub feature_count: usize,
    pub repaired_count: usize,
}

impl VectorDataset {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, MapError> {
        Self::open_with_options(path, LoadOptions::default())
    }

    pub fn crs_info(
        path: impl AsRef<Path>,
        fallback_crs: Option<&str>,
    ) -> Result<CrsInfo, MapError> {
        let dataset = Dataset::open(path)?;
        if dataset.layer_count() == 0 {
            return Err(MapError::NoLayers);
        }
        layer_crs(&dataset.layer(0)?, fallback_crs)
    }

    pub fn reproject(&mut self, target_crs: &str) -> Result<(), MapError> {
        if self.target_crs == target_crs {
            return Ok(());
        }
        for layer in &mut self.layers {
            layer.reproject(&self.target_crs, target_crs)?;
        }
        self.target_crs = target_crs.into();
        let mut bounds: Option<MapBounds> = None;
        for layer in &self.layers {
            for feature in &layer.features {
                match &mut bounds {
                    Some(bounds) => bounds.union(feature.bounds),
                    None => bounds = Some(feature.bounds),
                }
            }
        }
        self.bounds = bounds.ok_or(MapError::EmptyDataset)?;
        Ok(())
    }

    pub fn open_with_options(
        path: impl AsRef<Path>,
        options: LoadOptions,
    ) -> Result<Self, MapError> {
        let path = path.as_ref();
        let dataset = Dataset::open(path)?;
        if dataset.layer_count() == 0 {
            return Err(MapError::NoLayers);
        }

        let mut layers = Vec::with_capacity(dataset.layer_count());
        let mut dataset_bounds: Option<MapBounds> = None;
        let mut feature_count = 0;
        let mut repaired_count = 0;

        for layer_index in 0..dataset.layer_count() {
            let mut source_layer = dataset.layer(layer_index)?;
            let name = source_layer.name();
            let source_crs = layer_crs(&source_layer, options.source_crs.as_deref())?;
            let transformer = coordinate_transformer(&source_crs.definition, &options.target_crs)?;
            let mut features = Vec::new();

            for feature in source_layer.features() {
                let Some(gdal_geometry) = feature.geometry() else {
                    continue;
                };
                if gdal_geometry.is_empty() {
                    continue;
                }

                let (mut geometry, repaired) =
                    geometry_from_gdal(gdal_geometry, &name, options.repair_invalid)?;
                repaired_count += usize::from(repaired);
                if let Some(transformer) = &transformer {
                    transform_geometry(&mut geometry, transformer)?;
                }
                let Some(bounds) = MapBounds::from_geometry(&geometry) else {
                    continue;
                };
                match &mut dataset_bounds {
                    Some(dataset_bounds) => dataset_bounds.union(bounds),
                    None => dataset_bounds = Some(bounds),
                }
                let attributes = feature
                    .fields()
                    .map(|(name, value)| Attribute {
                        name,
                        value: AttributeValue::from(value),
                    })
                    .collect();
                features.push(Feature {
                    id: feature.fid(),
                    geometry,
                    bounds,
                    attributes,
                });
                feature_count += 1;
            }
            layers.push(VectorLayer {
                name,
                features,
                source_crs,
            });
        }

        let bounds = dataset_bounds.ok_or(MapError::EmptyDataset)?;
        Ok(Self {
            path: path.to_path_buf(),
            target_crs: options.target_crs,
            layers,
            bounds,
            feature_count,
            repaired_count,
        })
    }
}

fn geometry_from_gdal(
    geometry: &gdal::vector::Geometry,
    layer: &str,
    repair_invalid: bool,
) -> Result<(Geometry<f64>, bool), MapError> {
    let simple = matches!(
        geometry.geometry_name().as_str(),
        "POINT" | "MULTIPOINT" | "LINESTRING" | "MULTILINESTRING"
    );
    if (simple || geometry.is_valid())
        && let Ok(converted) = Geometry::try_from(geometry)
    {
        return Ok((converted, false));
    }

    let geos_geometry = geos::Geometry::new_from_wkt(&geometry.wkt()?)?;
    if geos_geometry.is_valid()? {
        return Ok((Geometry::try_from(&geos_geometry)?, false));
    }
    if !repair_invalid {
        return Err(MapError::InvalidGeometry {
            layer: layer.into(),
            reason: geos_geometry.is_valid_reason()?,
        });
    }
    let repaired = geos_geometry.make_valid()?;
    Ok((Geometry::try_from(&repaired)?, true))
}

pub fn crs_display_label(definition: &str) -> String {
    if is_engineering_crs(definition) {
        return "Custom CRS".into();
    }
    if definition.len() <= 40 && !definition.contains('[') {
        return definition.into();
    }
    let Ok(spatial_ref) = SpatialRef::from_wkt(definition) else {
        return "Custom CRS".into();
    };
    match (spatial_ref.auth_name(), spatial_ref.auth_code()) {
        (Some(authority), Ok(code)) => format!("{authority}:{code}"),
        _ => spatial_ref.name().unwrap_or_else(|| "Custom CRS".into()),
    }
}

fn layer_crs(layer: &impl LayerAccess, fallback_crs: Option<&str>) -> Result<CrsInfo, MapError> {
    if let Some(spatial_ref) = layer.spatial_ref() {
        let definition = spatial_ref.to_wkt()?;
        let label = crs_display_label(&definition);
        Ok(CrsInfo { definition, label })
    } else {
        let definition = fallback_crs
            .map(str::to_owned)
            .ok_or_else(|| MapError::MissingCrs {
                layer: layer.name(),
            })?;
        Ok(CrsInfo {
            label: definition.clone(),
            definition,
        })
    }
}

fn coordinate_transformer(
    from_crs: &str,
    to_crs: &str,
) -> Result<Option<CoordTransform>, MapError> {
    if from_crs == to_crs || is_engineering_crs(from_crs) || is_engineering_crs(to_crs) {
        return Ok(None);
    }
    let mut source = SpatialRef::from_definition(from_crs)?;
    let mut target = SpatialRef::from_definition(to_crs)?;
    source.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    target.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    Ok(Some(CoordTransform::new(&source, &target)?))
}

fn is_engineering_crs(definition: &str) -> bool {
    let definition = definition.trim_start();
    definition.starts_with("ENGCRS[")
        || definition.starts_with("LOCAL_CS[")
        || definition.contains("\"EngineeringCRS\"")
}

fn transform_point(point: &mut Point<f64>, transformer: &CoordTransform) -> Result<(), MapError> {
    let mut x = [point.x()];
    let mut y = [point.y()];
    transformer.transform_coords(&mut x, &mut y, &mut [])?;
    if !x[0].is_finite() || !y[0].is_finite() {
        return Err(MapError::NonFiniteCoordinate);
    }
    point.0 = Coord { x: x[0], y: y[0] };
    Ok(())
}

fn transform_line_string(
    line_string: &mut LineString<f64>,
    transformer: &CoordTransform,
) -> Result<(), MapError> {
    for coordinate in &mut line_string.0 {
        let mut point = Point(*coordinate);
        transform_point(&mut point, transformer)?;
        *coordinate = point.0;
    }
    Ok(())
}

fn transform_polygon(
    polygon: &mut geo_types::Polygon<f64>,
    transformer: &CoordTransform,
) -> Result<(), MapError> {
    polygon.try_exterior_mut(|ring| transform_line_string(ring, transformer))?;
    polygon.try_interiors_mut(|rings| {
        for ring in rings {
            transform_line_string(ring, transformer)?;
        }
        Ok::<(), MapError>(())
    })?;
    Ok(())
}

fn transform_geometry(
    geometry: &mut Geometry<f64>,
    transformer: &CoordTransform,
) -> Result<(), MapError> {
    match geometry {
        Geometry::Point(point) => transform_point(point, transformer),
        Geometry::Line(line) => {
            transform_point(&mut Point(line.start), transformer)?;
            transform_point(&mut Point(line.end), transformer)
        }
        Geometry::LineString(line_string) => transform_line_string(line_string, transformer),
        Geometry::Polygon(polygon) => transform_polygon(polygon, transformer),
        Geometry::MultiPoint(points) => {
            for point in points.0.iter_mut() {
                transform_point(point, transformer)?;
            }
            Ok(())
        }
        Geometry::MultiLineString(line_strings) => {
            for line_string in line_strings.0.iter_mut() {
                transform_line_string(line_string, transformer)?;
            }
            Ok(())
        }
        Geometry::MultiPolygon(polygons) => {
            for polygon in polygons.0.iter_mut() {
                transform_polygon(polygon, transformer)?;
            }
            Ok(())
        }
        Geometry::GeometryCollection(collection) => {
            for geometry in collection.0.iter_mut() {
                transform_geometry(geometry, transformer)?;
            }
            Ok(())
        }
        Geometry::Rect(rect) => {
            let mut min = Point(rect.min());
            let mut max = Point(rect.max());
            transform_point(&mut min, transformer)?;
            transform_point(&mut max, transformer)?;
            *rect = geo_types::Rect::new(min.0, max.0);
            Ok(())
        }
        Geometry::Triangle(triangle) => {
            let mut points = [
                Point(triangle.v1()),
                Point(triangle.v2()),
                Point(triangle.v3()),
            ];
            for point in &mut points {
                transform_point(point, transformer)?;
            }
            *triangle = geo_types::Triangle::new(points[0].0, points[1].0, points[2].0);
            Ok(())
        }
    }
}

fn visit_line_string(line_string: &LineString<f64>, visitor: &mut impl FnMut(Coord<f64>)) {
    for coordinate in &line_string.0 {
        visitor(*coordinate);
    }
}

fn visit_polygon(polygon: &geo_types::Polygon<f64>, visitor: &mut impl FnMut(Coord<f64>)) {
    visit_line_string(polygon.exterior(), visitor);
    for ring in polygon.interiors() {
        visit_line_string(ring, visitor);
    }
}

fn visit_coordinates(geometry: &Geometry<f64>, visitor: &mut impl FnMut(Coord<f64>)) {
    match geometry {
        Geometry::Point(point) => visitor(point.0),
        Geometry::Line(line) => {
            visitor(line.start);
            visitor(line.end);
        }
        Geometry::LineString(line_string) => visit_line_string(line_string, visitor),
        Geometry::Polygon(polygon) => visit_polygon(polygon, visitor),
        Geometry::MultiPoint(points) => {
            for point in &points.0 {
                visitor(point.0);
            }
        }
        Geometry::MultiLineString(line_strings) => {
            for line_string in &line_strings.0 {
                visit_line_string(line_string, visitor);
            }
        }
        Geometry::MultiPolygon(polygons) => {
            for polygon in &polygons.0 {
                visit_polygon(polygon, visitor);
            }
        }
        Geometry::GeometryCollection(collection) => {
            for geometry in &collection.0 {
                visit_coordinates(geometry, visitor);
            }
        }
        Geometry::Rect(rect) => {
            visitor(rect.min());
            visitor(rect.max());
        }
        Geometry::Triangle(triangle) => {
            visitor(triangle.v1());
            visitor(triangle.v2());
            visitor(triangle.v3());
        }
    }
}
