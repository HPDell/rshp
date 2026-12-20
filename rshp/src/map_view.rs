use std::{cell::Cell, path::Path, rc::Rc, sync::Arc};

use geo_types::{Coord, Geometry, LineString, Polygon};
use gpui::{
    Bounds, Context, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point,
    Render, ScrollDelta, ScrollWheelEvent, Window, canvas, div, point, prelude::*, px, rgb,
};

use crate::{
    GroupId, GroupUpdate, LayerGroup, LayerId, LayerNode, LayerTree, LayerTreeError, LayerTreeNode,
    LoadOptions, MapError, VectorDataset, VectorLayer, Viewport, crs_display_label,
};

const PALETTE: [u32; 6] = [0x2563eb, 0xdc2626, 0x059669, 0x9333ea, 0xd97706, 0x0891b2];

#[derive(Clone, Copy, Debug)]
pub struct MapStyle {
    pub background: Hsla,
    pub line_width: f32,
    pub point_radius: f32,
    pub polygon_opacity: f32,
    pub fit_padding: f32,
}

impl Default for MapStyle {
    fn default() -> Self {
        Self {
            background: rgb(0xf8fafc).into(),
            line_width: 1.5,
            point_radius: 4.0,
            polygon_opacity: 0.4,
            fit_padding: 32.0,
        }
    }
}

pub struct MapView {
    tree: Arc<LayerTree>,
    viewport: Rc<Cell<Viewport>>,
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    fit_pending: Rc<Cell<bool>>,
    dragging_from: Option<Point<Pixels>>,
    style: MapStyle,
}

impl MapView {
    pub fn new(dataset: VectorDataset) -> Self {
        Self::from_tree(LayerTree::from_dataset(dataset))
    }

    pub fn from_shared(dataset: Arc<VectorDataset>) -> Self {
        Self::new(dataset.as_ref().clone())
    }

    pub fn from_tree(tree: LayerTree) -> Self {
        Self::from_shared_tree(Arc::new(tree))
    }

    pub fn from_shared_tree(tree: Arc<LayerTree>) -> Self {
        Self {
            tree,
            viewport: Rc::new(Cell::new(Viewport::default())),
            canvas_bounds: Rc::new(Cell::new(None)),
            fit_pending: Rc::new(Cell::new(true)),
            dragging_from: None,
            style: MapStyle::default(),
        }
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, MapError> {
        Ok(Self::new(VectorDataset::open(path)?))
    }

    pub fn open_with_options(
        path: impl AsRef<Path>,
        options: LoadOptions,
    ) -> Result<Self, MapError> {
        Ok(Self::new(VectorDataset::open_with_options(path, options)?))
    }

    pub fn tree(&self) -> &LayerTree {
        &self.tree
    }

    pub fn shared_tree(&self) -> Arc<LayerTree> {
        Arc::clone(&self.tree)
    }

    pub fn set_tree(&mut self, tree: LayerTree, cx: &mut Context<Self>) {
        self.tree = Arc::new(tree);
        self.fit_pending.set(true);
        cx.notify();
    }

    pub fn set_crs(&mut self, target_crs: &str, cx: &mut Context<Self>) -> Result<(), MapError> {
        self.change_tree(cx, |tree| tree.reproject(target_crs))
    }

    pub fn group(&self, id: GroupId) -> Option<&LayerGroup> {
        self.tree.group(id)
    }

    pub fn add_group(
        &mut self,
        parent: GroupId,
        name: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Result<GroupId, LayerTreeError> {
        self.change_tree(cx, |tree| tree.add_group(parent, name))
    }

    pub fn update_group(
        &mut self,
        id: GroupId,
        update: GroupUpdate,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.update_group(id, update))
    }

    pub fn remove_group(
        &mut self,
        id: GroupId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.remove_group(id))
    }

    pub fn layer(&self, id: LayerId) -> Option<&VectorLayer> {
        self.tree.layer(id)
    }

    pub fn layer_node(&self, id: LayerId) -> Option<&LayerNode> {
        self.tree.layer_node(id)
    }

    pub fn add_layer(
        &mut self,
        parent: GroupId,
        layer: VectorLayer,
        cx: &mut Context<Self>,
    ) -> Result<LayerId, LayerTreeError> {
        self.change_tree(cx, |tree| tree.add_layer(parent, layer))
    }

    pub fn update_layer(
        &mut self,
        id: LayerId,
        layer: VectorLayer,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.update_layer(id, layer))
    }

    pub fn remove_layer(
        &mut self,
        id: LayerId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.remove_layer(id))
    }

    pub fn attach_group(
        &mut self,
        parent: GroupId,
        group: GroupId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.attach(parent, LayerTreeNode::Group(group)))
    }

    pub fn detach_group(
        &mut self,
        group: GroupId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.detach(LayerTreeNode::Group(group)))
    }

    pub fn attach_layer(
        &mut self,
        parent: GroupId,
        layer: LayerId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.attach(parent, LayerTreeNode::Layer(layer)))
    }

    pub fn detach_layer(
        &mut self,
        layer: LayerId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.detach(LayerTreeNode::Layer(layer)))
    }

    pub fn set_group_visible(
        &mut self,
        id: GroupId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.set_group_visible(id, visible))
    }

    pub fn set_layer_visible(
        &mut self,
        id: LayerId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.change_tree(cx, |tree| tree.set_layer_visible(id, visible))
    }

    fn change_tree<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut LayerTree) -> R,
    ) -> R {
        let result = change(Arc::make_mut(&mut self.tree));
        self.fit_pending.set(true);
        cx.notify();
        result
    }

    pub fn style(&self) -> MapStyle {
        self.style
    }

    pub fn set_style(&mut self, style: MapStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport.get()
    }

    pub fn set_viewport(&mut self, viewport: Viewport, cx: &mut Context<Self>) {
        self.fit_pending.set(false);
        self.viewport.set(viewport);
        cx.notify();
    }

    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.fit_pending.set(true);
        cx.notify();
    }

    pub fn zoom_by(&mut self, factor: f64, cx: &mut Context<Self>) {
        self.fit_pending.set(false);
        let mut viewport = self.viewport.get();
        if let Some(bounds) = self.canvas_bounds.get() {
            viewport.zoom_at(factor, bounds.center(), bounds);
        } else {
            viewport.pixels_per_unit *= factor;
        }
        self.viewport.set(viewport);
        cx.notify();
    }

    fn zoom_at(&self, factor: f64, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.canvas_bounds.get() else {
            return;
        };
        self.fit_pending.set(false);
        let mut viewport = self.viewport.get();
        viewport.zoom_at(factor, position, bounds);
        self.viewport.set(viewport);
        cx.notify();
    }
}

impl Render for MapView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = Arc::clone(&self.tree);
        let paint_tree = Arc::clone(&tree);
        let viewport = Rc::clone(&self.viewport);
        let canvas_bounds = Rc::clone(&self.canvas_bounds);
        let fit_pending = Rc::clone(&self.fit_pending);
        let style = self.style;
        let file_name = tree
            .metadata()
            .and_then(|metadata| metadata.path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| tree.group(tree.root()).expect("root group").name.clone());
        let target_crs = tree
            .metadata()
            .map(|metadata| crs_display_label(&metadata.target_crs))
            .unwrap_or_default();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(style.background)
            .text_color(rgb(0x172033))
            .child(
                div()
                    .h_10()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(0xd8dee9))
                    .bg(rgb(0xffffff))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(file_name)
                            .child(format!("{} features", tree.feature_count()))
                            .child(target_crs),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(button("-", cx, |this, cx| this.zoom_by(0.8, cx)))
                            .child(button("+", cx, |this, cx| this.zoom_by(1.25, cx)))
                            .child(button("Fit", cx, |this, cx| this.fit(cx)))
                            .child(
                                div()
                                    .pl_2()
                                    .text_xs()
                                    .text_color(rgb(0x64748b))
                                    .child("Drag to pan | Wheel to zoom"),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                canvas_bounds.set(Some(bounds));
                                if fit_pending.get()
                                    && bounds.size.width > px(0.0)
                                    && bounds.size.height > px(0.0)
                                {
                                    if let Some(map_bounds) = tree.visible_bounds() {
                                        let mut next = viewport.get();
                                        next.fit(map_bounds, bounds.size, style.fit_padding);
                                        viewport.set(next);
                                    }
                                    fit_pending.set(false);
                                }
                                viewport.get()
                            },
                            move |bounds, viewport, window, _| {
                                let visible = viewport.visible_bounds(bounds);
                                for (layer_index, layer) in
                                    paint_tree.visible_layers().into_iter().enumerate()
                                {
                                    let color = rgb(PALETTE[layer_index % PALETTE.len()]);
                                    for feature in &layer.features {
                                        if feature.bounds.intersects(visible) {
                                            paint_geometry(
                                                &feature.geometry,
                                                viewport,
                                                bounds,
                                                color.into(),
                                                style,
                                                window,
                                            );
                                        }
                                    }
                                }
                            },
                        )
                        .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.dragging_from = Some(event.position);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if !event.dragging() {
                            return;
                        }
                        if let Some(previous) = this.dragging_from.replace(event.position) {
                            this.fit_pending.set(false);
                            let mut viewport = this.viewport.get();
                            viewport.pan_by(event.position - previous);
                            this.viewport.set(viewport);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.dragging_from = None),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.dragging_from = None),
                    )
                    .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                        let amount = match event.delta {
                            ScrollDelta::Lines(delta) => delta.y as f64,
                            ScrollDelta::Pixels(delta) => f32::from(delta.y) as f64 / 100.0,
                        };
                        let factor = (-amount * 0.2).exp().clamp(0.5, 2.0);
                        this.zoom_at(factor, event.position, cx);
                    })),
            )
    }
}

fn button(
    label: &'static str,
    cx: &mut Context<MapView>,
    on_click: impl Fn(&mut MapView, &mut Context<MapView>) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .debug_selector(|| label.to_string())
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0xcbd5e1))
        .bg(rgb(0xf8fafc))
        .hover(|style| style.bg(rgb(0xe2e8f0)))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
}

fn paint_geometry(
    geometry: &Geometry<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    color: Hsla,
    style: MapStyle,
    window: &mut Window,
) {
    match geometry {
        Geometry::Point(point) => paint_point(point.0, viewport, bounds, color, style, window),
        Geometry::MultiPoint(points) => {
            for point in &points.0 {
                paint_point(point.0, viewport, bounds, color, style, window);
            }
        }
        Geometry::Line(line) => {
            let line_string = LineString(vec![line.start, line.end]);
            paint_line(&line_string, viewport, bounds, color, style, window);
        }
        Geometry::LineString(line_string) => {
            paint_line(line_string, viewport, bounds, color, style, window)
        }
        Geometry::MultiLineString(line_strings) => {
            for line_string in &line_strings.0 {
                paint_line(line_string, viewport, bounds, color, style, window);
            }
        }
        Geometry::Polygon(polygon) => {
            paint_polygon(polygon, viewport, bounds, color, style, window)
        }
        Geometry::MultiPolygon(polygons) => {
            for polygon in &polygons.0 {
                paint_polygon(polygon, viewport, bounds, color, style, window);
            }
        }
        Geometry::GeometryCollection(collection) => {
            for geometry in &collection.0 {
                paint_geometry(geometry, viewport, bounds, color, style, window);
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
            paint_polygon(&polygon, viewport, bounds, color, style, window);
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
            paint_polygon(&polygon, viewport, bounds, color, style, window);
        }
    }
}

fn paint_point(
    coordinate: Coord<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    color: Hsla,
    style: MapStyle,
    window: &mut Window,
) {
    let center = viewport.map_to_screen(coordinate, bounds);
    let radius = px(style.point_radius);
    let mut builder = PathBuilder::fill();
    builder.move_to(point(center.x + radius, center.y));
    builder.arc_to(
        point(radius, radius),
        px(0.0),
        false,
        false,
        point(center.x - radius, center.y),
    );
    builder.arc_to(
        point(radius, radius),
        px(0.0),
        false,
        false,
        point(center.x + radius, center.y),
    );
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn add_line(
    builder: &mut PathBuilder,
    line: &LineString<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
) {
    if line.0.len() < 2 {
        return;
    }
    for (index, coordinate) in line.0.iter().enumerate() {
        let position = viewport.map_to_screen(*coordinate, bounds);
        if index == 0 {
            builder.move_to(position);
        } else {
            builder.line_to(position);
        }
    }
}

fn paint_line(
    line: &LineString<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    color: Hsla,
    style: MapStyle,
    window: &mut Window,
) {
    if line.0.is_empty() {
        return;
    }
    if line.0.len() == 1 {
        paint_point(line.0[0], viewport, bounds, color, style, window);
        return;
    }
    let mut builder = PathBuilder::stroke(px(style.line_width));
    add_line(&mut builder, line, viewport, bounds);
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_polygon(
    polygon: &Polygon<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    color: Hsla,
    style: MapStyle,
    window: &mut Window,
) {
    if polygon.exterior().0.is_empty() {
        return;
    }

    let mut fill = PathBuilder::fill();
    add_ring(&mut fill, polygon.exterior(), viewport, bounds);
    for ring in polygon.interiors() {
        add_ring(&mut fill, ring, viewport, bounds);
    }
    if let Ok(path) = fill.build() {
        window.paint_path(path, color.alpha(style.polygon_opacity));
    }

    let mut stroke = PathBuilder::stroke(px(style.line_width));
    add_ring(&mut stroke, polygon.exterior(), viewport, bounds);
    for ring in polygon.interiors() {
        add_ring(&mut stroke, ring, viewport, bounds);
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}

fn add_ring(
    builder: &mut PathBuilder,
    ring: &LineString<f64>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
) {
    if ring.0.is_empty() {
        return;
    }
    for (index, coordinate) in ring.0.iter().enumerate() {
        let position = viewport.map_to_screen(*coordinate, bounds);
        if index == 0 {
            builder.move_to(position);
        } else {
            builder.line_to(position);
        }
    }
    builder.close();
}
