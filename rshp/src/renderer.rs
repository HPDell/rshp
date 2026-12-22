use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, rc::Rc, sync::Arc};

use gdal::vector::ToGdal;
use geo_types::{Coord, Geometry, LineString, Polygon};
use gpui::{
    App, Bounds, Corners, FillOptions, FillRule, Image, ImageFormat, PathBuilder, PathStyle,
    Pixels, Point, RenderImage, StrokeOptions, Window, point, px,
};
use lyon::tessellation::{LineCap, LineJoin};

use crate::{
    Feature, LayerId, MapBounds, Viewport,
    symbology::{Color, FillPattern, LayerSymbology, LineEnd, LineType, PointShape, SymbolValue},
};

pub(crate) type ImageCache = Rc<RefCell<BTreeMap<PathBuf, Arc<RenderImage>>>>;
const SIMPLIFICATION_STEPS_PER_OCTAVE: i32 = 16;
pub(crate) type SimplificationCache =
    Rc<RefCell<BTreeMap<LayerId, (i32, Arc<Vec<Geometry<f64>>>)>>>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_layer(
    layer_id: LayerId,
    features: &[Feature],
    visible: MapBounds,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    images: ImageCache,
    simplifications: SimplificationCache,
    window: &mut Window,
    cx: &mut App,
) {
    let geometries = simplified_geometries(layer_id, features, viewport, simplifications);
    if let Some(style) = StaticStyle::new(symbology)
        && paint_static_layer(
            features,
            &geometries,
            visible,
            &style,
            viewport,
            bounds,
            window,
        )
    {
        return;
    }
    for (index, feature) in features.iter().enumerate() {
        if feature.bounds.intersects(visible) {
            paint_feature(
                feature,
                &geometries[index],
                symbology,
                viewport,
                bounds,
                images.clone(),
                window,
                cx,
            );
        }
    }
}

fn simplified_geometries(
    layer_id: LayerId,
    features: &[Feature],
    viewport: Viewport,
    cache: SimplificationCache,
) -> Arc<Vec<Geometry<f64>>> {
    let (level, tolerance) = simplification_tolerance(viewport.pixels_per_unit);
    if let Some((cached_level, geometries)) = cache.borrow().get(&layer_id)
        && *cached_level == level
    {
        return Arc::clone(geometries);
    }
    let geometries = Arc::new(
        features
            .iter()
            .map(|feature| simplify_geometry(&feature.geometry, tolerance))
            .collect::<Vec<_>>(),
    );
    cache
        .borrow_mut()
        .insert(layer_id, (level, Arc::clone(&geometries)));
    geometries
}

fn simplification_tolerance(pixels_per_unit: f64) -> (i32, f64) {
    let level = (-pixels_per_unit.log2() * SIMPLIFICATION_STEPS_PER_OCTAVE as f64).floor() as i32;
    let tolerance = 2.0f64.powf(level as f64 / SIMPLIFICATION_STEPS_PER_OCTAVE as f64);
    (level, tolerance)
}

fn simplify_geometry(geometry: &Geometry<f64>, tolerance: f64) -> Geometry<f64> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return geometry.clone();
    }
    geometry
        .to_gdal()
        .ok()
        .and_then(|geometry| geometry.simplify_preserve_topology(tolerance).ok())
        .and_then(|geometry| Geometry::try_from(&geometry).ok())
        .unwrap_or_else(|| geometry.clone())
}

#[derive(Clone, Copy)]
struct StaticStyle {
    point_size: f32,
    point_fill: Color,
    point_col: Color,
    point_lwd: f32,
    point_fill_alpha: f32,
    point_col_alpha: f32,
    line_col: Color,
    line_lwd: f32,
    line_alpha: f32,
    linejoin: crate::symbology::LineJoin,
    lineend: LineEnd,
    polygon_fill: Color,
    polygon_col: Color,
    polygon_lwd: f32,
    polygon_fill_alpha: f32,
    polygon_col_alpha: f32,
}

impl StaticStyle {
    fn new(style: &LayerSymbology) -> Option<Self> {
        macro_rules! constant {
            ($value:expr) => {
                match &$value {
                    SymbolValue::Constant(value) => *value,
                    SymbolValue::Mapped(_) => return None,
                }
            };
        }
        if !matches!(
            style.points.shape,
            SymbolValue::Constant(PointShape::Circle)
        ) || !matches!(style.points.lty, SymbolValue::Constant(LineType::Solid))
            || !matches!(style.lines.lty, SymbolValue::Constant(LineType::Solid))
            || !matches!(style.polygons.lty, SymbolValue::Constant(LineType::Solid))
            || !matches!(
                style.polygons.pattern,
                SymbolValue::Constant(FillPattern::None)
            )
        {
            return None;
        }
        Some(Self {
            point_size: constant!(style.points.size),
            point_fill: constant!(style.points.fill),
            point_col: constant!(style.points.col),
            point_lwd: constant!(style.points.lwd),
            point_fill_alpha: constant!(style.points.fill_alpha),
            point_col_alpha: constant!(style.points.col_alpha),
            line_col: constant!(style.lines.col),
            line_lwd: constant!(style.lines.lwd),
            line_alpha: constant!(style.lines.col_alpha),
            linejoin: style.lines.linejoin,
            lineend: style.lines.lineend,
            polygon_fill: constant!(style.polygons.fill),
            polygon_col: constant!(style.polygons.col),
            polygon_lwd: constant!(style.polygons.lwd),
            polygon_fill_alpha: constant!(style.polygons.fill_alpha),
            polygon_col_alpha: constant!(style.polygons.col_alpha),
        })
    }
}

const MAX_STATIC_BATCH_VERTICES: usize = 4096;

struct StaticBatch {
    point_fill: PathBuilder,
    point_stroke: PathBuilder,
    line_stroke: PathBuilder,
    polygon_fill: PathBuilder,
    polygon_stroke: PathBuilder,
    vertices: usize,
}

impl StaticBatch {
    fn new(style: &StaticStyle) -> Self {
        Self {
            point_fill: PathBuilder::fill().with_style(PathStyle::Fill(
                FillOptions::default().with_fill_rule(FillRule::NonZero),
            )),
            point_stroke: stroke_builder(
                style.point_lwd,
                LineType::Solid,
                style.linejoin,
                style.lineend,
            ),
            line_stroke: stroke_builder(
                style.line_lwd,
                LineType::Solid,
                style.linejoin,
                style.lineend,
            ),
            polygon_fill: PathBuilder::fill(),
            polygon_stroke: stroke_builder(
                style.polygon_lwd,
                LineType::Solid,
                style.linejoin,
                style.lineend,
            ),
            vertices: 0,
        }
    }

    fn needs_flush(&self, additional_vertices: usize) -> bool {
        self.vertices > 0
            && self.vertices.saturating_add(additional_vertices) > MAX_STATIC_BATCH_VERTICES
    }

    fn paint(&mut self, style: &StaticStyle, window: &mut Window) {
        let batch = std::mem::replace(self, Self::new(style));
        if let Ok(path) = batch.point_fill.build() {
            window.paint_path(path, style.point_fill.gpui(style.point_fill_alpha));
        }
        if let Ok(path) = batch.point_stroke.build() {
            window.paint_path(path, style.point_col.gpui(style.point_col_alpha));
        }
        if let Ok(path) = batch.line_stroke.build() {
            window.paint_path(path, style.line_col.gpui(style.line_alpha));
        }
        if let Ok(path) = batch.polygon_fill.build() {
            window.paint_path(path, style.polygon_fill.gpui(style.polygon_fill_alpha));
        }
        if let Ok(path) = batch.polygon_stroke.build() {
            window.paint_path(path, style.polygon_col.gpui(style.polygon_col_alpha));
        }
    }
}

fn paint_static_layer(
    features: &[Feature],
    geometries: &[Geometry<f64>],
    visible: MapBounds,
    style: &StaticStyle,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> bool {
    let mut batch = StaticBatch::new(style);
    for (index, feature) in features.iter().enumerate() {
        if !feature.bounds.intersects(visible) {
            continue;
        }
        let geometry = &geometries[index];
        let vertices = geometry_vertex_count(geometry);
        if batch.needs_flush(vertices) {
            batch.paint(style, window);
        }
        if !add_static_geometry(
            geometry,
            style,
            viewport,
            bounds,
            &mut batch.point_fill,
            &mut batch.point_stroke,
            &mut batch.line_stroke,
            &mut batch.polygon_fill,
            &mut batch.polygon_stroke,
        ) {
            return false;
        }
        batch.vertices = batch.vertices.saturating_add(vertices);
    }
    batch.paint(style, window);
    true
}

fn geometry_vertex_count(geometry: &Geometry<f64>) -> usize {
    fn line_string_len(line: &LineString<f64>) -> usize {
        line.0.len()
    }
    fn polygon_len(polygon: &Polygon<f64>) -> usize {
        std::iter::once(polygon.exterior())
            .chain(polygon.interiors())
            .map(line_string_len)
            .sum()
    }

    match geometry {
        Geometry::Point(_) => 1,
        Geometry::Line(_) => 2,
        Geometry::Rect(_) => 5,
        Geometry::Triangle(_) => 4,
        Geometry::MultiPoint(points) => points.0.len(),
        Geometry::LineString(line) => line_string_len(line),
        Geometry::MultiLineString(lines) => lines.0.iter().map(line_string_len).sum(),
        Geometry::Polygon(polygon) => polygon_len(polygon),
        Geometry::MultiPolygon(polygons) => polygons.0.iter().map(polygon_len).sum(),
        Geometry::GeometryCollection(collection) => {
            collection.0.iter().map(geometry_vertex_count).sum()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_static_geometry(
    geometry: &Geometry<f64>,
    style: &StaticStyle,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    point_fill: &mut PathBuilder,
    point_stroke: &mut PathBuilder,
    line_stroke: &mut PathBuilder,
    polygon_fill: &mut PathBuilder,
    polygon_stroke: &mut PathBuilder,
) -> bool {
    match geometry {
        Geometry::Point(point) => add_static_circle(
            point.0,
            style.point_size,
            viewport,
            bounds,
            point_fill,
            point_stroke,
        ),
        Geometry::MultiPoint(points) => {
            for point in &points.0 {
                add_static_circle(
                    point.0,
                    style.point_size,
                    viewport,
                    bounds,
                    point_fill,
                    point_stroke,
                );
            }
        }
        Geometry::Line(line) => {
            let line = LineString(vec![line.start, line.end]);
            add_line(line_stroke, &line, viewport, bounds);
        }
        Geometry::LineString(line) => add_line(line_stroke, line, viewport, bounds),
        Geometry::MultiLineString(lines) => {
            for line in &lines.0 {
                add_line(line_stroke, line, viewport, bounds);
            }
        }
        Geometry::Polygon(polygon) => {
            add_static_polygon(polygon, viewport, bounds, polygon_fill, polygon_stroke)
        }
        Geometry::MultiPolygon(polygons) => {
            for polygon in &polygons.0 {
                add_static_polygon(polygon, viewport, bounds, polygon_fill, polygon_stroke);
            }
        }
        Geometry::GeometryCollection(collection) => {
            for geometry in &collection.0 {
                if !add_static_geometry(
                    geometry,
                    style,
                    viewport,
                    bounds,
                    point_fill,
                    point_stroke,
                    line_stroke,
                    polygon_fill,
                    polygon_stroke,
                ) {
                    return false;
                }
            }
        }
        Geometry::Rect(_) | Geometry::Triangle(_) => return false,
    }
    true
}

fn add_static_circle(
    coordinate: Coord<f64>,
    size: f32,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    fill: &mut PathBuilder,
    stroke: &mut PathBuilder,
) {
    let center = viewport.map_to_screen(coordinate, bounds);
    let radius = size.max(0.5);
    let mut vertices = Vec::with_capacity(8);
    for index in 0..8 {
        let angle = index as f32 * std::f32::consts::TAU / 8.0;
        vertices.push(point(
            center.x + px(radius * angle.cos()),
            center.y + px(radius * angle.sin()),
        ));
    }
    for builder in [fill, stroke] {
        builder.add_polygon(&vertices, true);
    }
}

fn add_static_polygon(
    polygon: &Polygon<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    fill: &mut PathBuilder,
    stroke: &mut PathBuilder,
) {
    for builder in [fill, stroke] {
        add_ring(builder, polygon.exterior(), viewport, bounds);
        for ring in polygon.interiors() {
            add_ring(builder, ring, viewport, bounds);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_feature(
    feature: &Feature,
    geometry: &Geometry<f64>,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    images: ImageCache,
    window: &mut Window,
    cx: &mut App,
) {
    paint_geometry(
        geometry, feature, symbology, viewport, bounds, images, window, cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_geometry(
    geometry: &Geometry<f64>,
    feature: &Feature,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    images: ImageCache,
    window: &mut Window,
    cx: &mut App,
) {
    match geometry {
        Geometry::Point(point) => paint_point(
            point.0, feature, symbology, viewport, bounds, images, window, cx,
        ),
        Geometry::MultiPoint(points) => {
            for point in &points.0 {
                paint_point(
                    point.0,
                    feature,
                    symbology,
                    viewport,
                    bounds,
                    images.clone(),
                    window,
                    cx,
                );
            }
        }
        Geometry::Line(line) => {
            let line = LineString(vec![line.start, line.end]);
            paint_line(&line, feature, symbology, viewport, bounds, window);
        }
        Geometry::LineString(line) => {
            paint_line(line, feature, symbology, viewport, bounds, window)
        }
        Geometry::MultiLineString(lines) => {
            for line in &lines.0 {
                paint_line(line, feature, symbology, viewport, bounds, window);
            }
        }
        Geometry::Polygon(polygon) => {
            paint_polygon(polygon, feature, symbology, viewport, bounds, window)
        }
        Geometry::MultiPolygon(polygons) => {
            for polygon in &polygons.0 {
                paint_polygon(polygon, feature, symbology, viewport, bounds, window);
            }
        }
        Geometry::GeometryCollection(collection) => {
            for geometry in &collection.0 {
                paint_geometry(
                    geometry,
                    feature,
                    symbology,
                    viewport,
                    bounds,
                    images.clone(),
                    window,
                    cx,
                );
            }
        }
        Geometry::Rect(rect) => {
            let min = rect.min();
            let max = rect.max();
            let polygon = Polygon::new(
                LineString(vec![
                    Coord { x: min.x, y: min.y },
                    Coord { x: max.x, y: min.y },
                    Coord { x: max.x, y: max.y },
                    Coord { x: min.x, y: max.y },
                    Coord { x: min.x, y: min.y },
                ]),
                Vec::new(),
            );
            paint_polygon(&polygon, feature, symbology, viewport, bounds, window);
        }
        Geometry::Triangle(triangle) => {
            let polygon = Polygon::new(
                LineString(vec![
                    triangle.v1(),
                    triangle.v2(),
                    triangle.v3(),
                    triangle.v1(),
                ]),
                Vec::new(),
            );
            paint_polygon(&polygon, feature, symbology, viewport, bounds, window);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_point(
    coordinate: Coord<f64>,
    feature: &Feature,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    images: ImageCache,
    window: &mut Window,
    cx: &mut App,
) {
    let style = &symbology.points;
    let size = style.size.evaluate(feature, 8.0).max(0.5);
    let fill = style.fill.evaluate(feature, fallback_color());
    let color = style.col.evaluate(feature, fallback_color());
    let fill_alpha = style.fill_alpha.evaluate(feature, 1.0);
    let col_alpha = style.col_alpha.evaluate(feature, 1.0);
    let shape = style.shape.evaluate(feature, PointShape::Circle);
    let center = viewport.map_to_screen(coordinate, bounds);

    if let PointShape::Image(ref path) = shape
        && paint_image(path.clone(), center, size, images, window, cx)
    {
        return;
    }

    let mut fill_builder = PathBuilder::fill();
    let mut stroke_builder = stroke_builder(
        style.lwd.evaluate(feature, 1.0),
        style.lty.evaluate(feature, LineType::Solid),
        symbology.lines.linejoin,
        symbology.lines.lineend,
    );
    let radius = px(size);
    match shape {
        PointShape::Circle | PointShape::Image(_) => {
            fill_builder.move_to(point(center.x + radius, center.y));
            fill_builder.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                false,
                point(center.x - radius, center.y),
            );
            fill_builder.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                false,
                point(center.x + radius, center.y),
            );
            fill_builder.close();
            stroke_builder.move_to(point(center.x + radius, center.y));
            stroke_builder.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                false,
                point(center.x - radius, center.y),
            );
            stroke_builder.arc_to(
                point(radius, radius),
                px(0.0),
                false,
                false,
                point(center.x + radius, center.y),
            );
            stroke_builder.close();
        }
        PointShape::Square | PointShape::Diamond => {
            let mut points = vec![
                point(center.x - radius, center.y - radius),
                point(center.x + radius, center.y - radius),
                point(center.x + radius, center.y + radius),
                point(center.x - radius, center.y + radius),
            ];
            if shape == PointShape::Diamond {
                points = vec![
                    point(center.x, center.y - radius),
                    point(center.x + radius, center.y),
                    point(center.x, center.y + radius),
                    point(center.x - radius, center.y),
                ];
            }
            fill_builder.add_polygon(&points, true);
            stroke_builder.add_polygon(&points, true);
        }
        PointShape::Triangle => {
            let points = vec![
                point(center.x, center.y - radius),
                point(center.x + radius, center.y + radius),
                point(center.x - radius, center.y + radius),
            ];
            fill_builder.add_polygon(&points, true);
            stroke_builder.add_polygon(&points, true);
        }
        PointShape::Cross | PointShape::Plus => {
            let diagonal = shape == PointShape::Cross;
            let directions: [(f32, f32); 2] = if diagonal {
                [(-1.0, -1.0), (1.0, -1.0)]
            } else {
                [(0.0, -1.0), (-1.0, 0.0)]
            };
            for (dx, dy) in directions {
                stroke_builder.move_to(point(center.x + radius * dx, center.y + radius * dy));
                stroke_builder.line_to(point(center.x - radius * dx, center.y - radius * dy));
            }
        }
        PointShape::Star => {
            let mut points = Vec::with_capacity(10);
            for index in 0..10 {
                let angle =
                    -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
                let current_radius = if index % 2 == 0 { size } else { size * 0.45 };
                points.push(point(
                    center.x + px(current_radius * angle.cos()),
                    center.y + px(current_radius * angle.sin()),
                ));
            }
            fill_builder.add_polygon(&points, true);
            stroke_builder.add_polygon(&points, true);
        }
    }
    if let Ok(path) = fill_builder.build()
        && shape != PointShape::Cross
        && shape != PointShape::Plus
    {
        window.paint_path(path, fill.gpui(fill_alpha));
    }
    if let Ok(path) = stroke_builder.build() {
        window.paint_path(path, color.gpui(col_alpha));
    }
}

fn paint_line(
    line: &LineString<f64>,
    feature: &Feature,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    if line.0.is_empty() {
        return;
    }
    let style = &symbology.lines;
    let color = style.col.evaluate(feature, fallback_color());
    let alpha = style.col_alpha.evaluate(feature, 1.0);
    let mut builder = stroke_builder(
        style.lwd.evaluate(feature, 2.0),
        style.lty.evaluate(feature, LineType::Solid),
        style.linejoin,
        style.lineend,
    );
    add_line(&mut builder, line, viewport, bounds);
    if let Ok(path) = builder.build() {
        window.paint_path(path, color.gpui(alpha));
    }
}

fn paint_polygon(
    polygon: &Polygon<f64>,
    feature: &Feature,
    symbology: &LayerSymbology,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    if polygon.exterior().0.is_empty() {
        return;
    }
    let style = &symbology.polygons;
    let fill = style.fill.evaluate(feature, fallback_color());
    let fill_alpha = style.fill_alpha.evaluate(feature, 0.4);
    let col = style.col.evaluate(feature, fallback_color());
    let col_alpha = style.col_alpha.evaluate(feature, 1.0);

    let mut fill_builder = PathBuilder::fill();
    add_ring(&mut fill_builder, polygon.exterior(), viewport, bounds);
    for ring in polygon.interiors() {
        add_ring(&mut fill_builder, ring, viewport, bounds);
    }
    if let Ok(path) = fill_builder.build() {
        window.paint_path(path, fill.gpui(fill_alpha));
    }

    let pattern = style.pattern.evaluate(feature, FillPattern::None);
    if pattern != FillPattern::None {
        paint_pattern(
            polygon, feature, symbology, pattern, viewport, bounds, window,
        );
    }

    let mut stroke = stroke_builder(
        style.lwd.evaluate(feature, 1.5),
        style.lty.evaluate(feature, LineType::Solid),
        style.linejoin,
        style.lineend,
    );
    add_ring(&mut stroke, polygon.exterior(), viewport, bounds);
    for ring in polygon.interiors() {
        add_ring(&mut stroke, ring, viewport, bounds);
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, col.gpui(col_alpha));
    }
}

fn paint_pattern(
    polygon: &Polygon<f64>,
    feature: &Feature,
    symbology: &LayerSymbology,
    pattern: FillPattern,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let style = &symbology.polygons;
    let density = style.pattern_density.evaluate(feature, 0.5).clamp(0.0, 1.0);
    let spacing = 32.0 - density * 24.0;
    let color = style.pattern_col.evaluate(feature, fallback_color());
    let alpha = style.col_alpha.evaluate(feature, 1.0);
    let size = style.pattern_size.evaluate(feature, 1.0);
    let screen = polygon
        .exterior()
        .0
        .iter()
        .map(|coordinate| viewport.map_to_screen(*coordinate, bounds))
        .collect::<Vec<_>>();
    let Some((min, max)) = screen_bounds(&screen) else {
        return;
    };

    let horizontal = pattern == FillPattern::Hatch || pattern == FillPattern::CrossHatch;
    let vertical = pattern == FillPattern::CrossHatch;
    let dots = pattern == FillPattern::Dots;
    let mut y = min.y;
    while y <= max.y {
        let mut x = min.x;
        while x <= max.x {
            let center = point(x, y);
            if dots && inside_polygon(polygon, center, viewport, bounds) {
                let mut dot = PathBuilder::fill();
                let radius = px(size.max(0.5));
                dot.move_to(point(center.x + radius, center.y));
                dot.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    false,
                    point(center.x - radius, center.y),
                );
                dot.arc_to(
                    point(radius, radius),
                    px(0.0),
                    false,
                    false,
                    point(center.x + radius, center.y),
                );
                dot.close();
                if let Ok(path) = dot.build() {
                    window.paint_path(path, color.gpui(alpha));
                }
            }
            x += px(spacing);
        }
        if horizontal {
            paint_scanline(
                polygon,
                f32::from(y),
                true,
                size,
                color.gpui(alpha),
                viewport,
                bounds,
                window,
            );
        }
        y += px(spacing);
    }
    if vertical {
        let mut x = min.x;
        while x <= max.x {
            paint_scanline(
                polygon,
                f32::from(x),
                false,
                size,
                color.gpui(alpha),
                viewport,
                bounds,
                window,
            );
            x += px(spacing);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_scanline(
    polygon: &Polygon<f64>,
    value: f32,
    horizontal: bool,
    width: f32,
    color: gpui::Hsla,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let mut intersections = Vec::new();
    for ring in std::iter::once(polygon.exterior()).chain(polygon.interiors()) {
        for segment in ring.0.windows(2) {
            let a = viewport.map_to_screen(segment[0], bounds);
            let b = viewport.map_to_screen(segment[1], bounds);
            let (a_value, b_value, a_cross, b_cross) = if horizontal {
                (
                    f32::from(a.y),
                    f32::from(b.y),
                    f32::from(a.x),
                    f32::from(b.x),
                )
            } else {
                (
                    f32::from(a.x),
                    f32::from(b.x),
                    f32::from(a.y),
                    f32::from(b.y),
                )
            };
            if (a_value <= value && b_value > value) || (b_value <= value && a_value > value) {
                let fraction = (value - a_value) / (b_value - a_value);
                intersections.push(a_cross + (b_cross - a_cross) * fraction);
            }
        }
    }
    intersections.sort_by(f32::total_cmp);
    for pair in intersections.chunks_exact(2) {
        let mut builder = PathBuilder::stroke(px(width));
        if horizontal {
            builder.move_to(point(px(pair[0]), px(value)));
            builder.line_to(point(px(pair[1]), px(value)));
        } else {
            builder.move_to(point(px(value), px(pair[0])));
            builder.line_to(point(px(value), px(pair[1])));
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
}

fn inside_polygon(
    polygon: &Polygon<f64>,
    point: Point<Pixels>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
) -> bool {
    let mut inside = false;
    for ring in std::iter::once(polygon.exterior()).chain(polygon.interiors()) {
        for segment in ring.0.windows(2) {
            let a = viewport.map_to_screen(segment[0], bounds);
            let b = viewport.map_to_screen(segment[1], bounds);
            let ax = f32::from(a.x);
            let ay = f32::from(a.y);
            let bx = f32::from(b.x);
            let by = f32::from(b.y);
            let px = f32::from(point.x);
            let py = f32::from(point.y);
            if (ay > py) != (by > py) && px < (bx - ax) * (py - ay) / (by - ay) + ax {
                inside = !inside;
            }
        }
    }
    inside
}

fn screen_bounds(points: &[Point<Pixels>]) -> Option<(Point<Pixels>, Point<Pixels>)> {
    let first = *points.first()?;
    let mut min = first;
    let mut max = first;
    for point in points {
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
    }
    Some((min, max))
}

fn paint_image(
    path: PathBuf,
    center: Point<Pixels>,
    size: f32,
    cache: ImageCache,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(image) = cache.borrow().get(&path).cloned() {
        return paint_image_data(image, center, size, window);
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = match extension.as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => ImageFormat::Png,
    };
    let image = Arc::new(Image::from_bytes(format, bytes));
    let Some(render) = image
        .clone()
        .get_render_image(window, cx)
        .or_else(|| image.use_render_image(window, cx))
    else {
        return false;
    };
    cache.borrow_mut().insert(path, render.clone());
    paint_image_data(render, center, size, window)
}

fn paint_image_data(
    image: Arc<RenderImage>,
    center: Point<Pixels>,
    size: f32,
    window: &mut Window,
) -> bool {
    let side = px(size * 2.0);
    let bounds = Bounds {
        origin: point(center.x - side / 2.0, center.y - side / 2.0),
        size: gpui::size(side, side),
    };
    window
        .paint_image(bounds, Corners::default(), image, 0, false)
        .is_ok()
}

fn stroke_builder(
    width: f32,
    line_type: LineType,
    join: crate::symbology::LineJoin,
    end: LineEnd,
) -> PathBuilder {
    let cap = match end {
        LineEnd::Round => LineCap::Round,
        LineEnd::Butt => LineCap::Butt,
        LineEnd::Square => LineCap::Square,
    };
    let options = StrokeOptions::default()
        .with_line_width(width.max(0.1))
        .with_line_join(match join {
            crate::symbology::LineJoin::Round => LineJoin::Round,
            crate::symbology::LineJoin::Bevel => LineJoin::Bevel,
            crate::symbology::LineJoin::Miter => LineJoin::Miter,
        })
        .with_start_cap(cap)
        .with_end_cap(cap);
    let builder = PathBuilder::stroke(px(width.max(0.1))).with_style(PathStyle::Stroke(options));
    match line_type {
        LineType::Solid => builder,
        LineType::Dashed => builder.dash_array(&[px(8.0), px(4.0)]),
        LineType::Dotted => builder.dash_array(&[px(1.0), px(3.0)]),
        LineType::DotDash => builder.dash_array(&[px(1.0), px(3.0), px(8.0), px(3.0)]),
        LineType::LongDash => builder.dash_array(&[px(16.0), px(6.0)]),
        LineType::TwoDash => builder.dash_array(&[px(12.0), px(4.0), px(3.0), px(4.0)]),
    }
}

fn add_line(
    builder: &mut PathBuilder,
    line: &LineString<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
) {
    for (index, coordinate) in line.0.iter().enumerate() {
        let position = viewport.map_to_screen(*coordinate, bounds);
        if index == 0 {
            builder.move_to(position);
        } else {
            builder.line_to(position);
        }
    }
}

fn add_ring(
    builder: &mut PathBuilder,
    ring: &LineString<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
) {
    add_line(builder, ring, viewport, bounds);
    builder.close();
}

fn fallback_color() -> crate::symbology::Color {
    crate::symbology::Color::new(0x25, 0x63, 0xeb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{LineString, Polygon};

    #[test]
    fn static_batches_flush_before_exceeding_the_vertex_budget() {
        let style = StaticStyle::new(&LayerSymbology::new(Color::new(0x25, 0x63, 0xeb))).unwrap();
        let mut batch = StaticBatch::new(&style);
        assert!(!batch.needs_flush(MAX_STATIC_BATCH_VERTICES + 1));

        batch.vertices = MAX_STATIC_BATCH_VERTICES - 100;
        assert!(!batch.needs_flush(100));
        assert!(batch.needs_flush(101));
    }

    #[test]
    fn simplification_tolerance_does_not_exceed_one_screen_pixel() {
        for scale in [0.01, 1.0, 1.1, 100.0] {
            let (_, tolerance) = simplification_tolerance(scale);
            assert!(tolerance <= 1.0 / scale);
            assert!(tolerance > 0.5 / scale);
        }
    }

    #[test]
    fn gdal_simplification_removes_subpixel_vertices() {
        let geometry = Geometry::LineString(LineString::from(vec![
            (0.0, 0.0),
            (0.1, 0.01),
            (0.2, -0.01),
            (10.0, 0.0),
        ]));
        let simplified = simplify_geometry(&geometry, 0.5);
        let Geometry::LineString(line) = simplified else {
            panic!("simplification changed the geometry type");
        };
        assert_eq!(line.0.len(), 2);
    }

    #[test]
    fn geometry_vertex_count_includes_all_polygon_rings() {
        let polygon = Polygon::new(
            LineString::from(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.0)]),
            vec![LineString::from(vec![
                (0.2, 0.2),
                (0.3, 0.2),
                (0.3, 0.3),
                (0.2, 0.2),
            ])],
        );
        assert_eq!(geometry_vertex_count(&Geometry::Polygon(polygon)), 8);
    }
}
