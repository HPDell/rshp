use std::{cell::Cell, collections::BTreeMap, path::Path, rc::Rc, sync::Arc};

use gpui_kit::{
    Bounds, Context, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, Window, canvas, div, prelude::*, px, rgb,
};

use crate::{
    GroupId, GroupUpdate, LayerGroup, LayerId, LayerNode, LayerTree, LayerTreeError, LayerTreeNode,
    LoadOptions, MapError, VectorDataset, VectorLayer, Viewport,
    renderer::{ImageCache, RenderCache, paint_layer},
    symbology::{Color, LayerSymbology},
};

const PALETTE: [u32; 6] = [0x2563eb, 0xdc2626, 0x059669, 0x9333ea, 0xd97706, 0x0891b2];

#[derive(Clone, Copy, Debug)]
pub struct MapStyle {
    pub background: Hsla,
    pub control_background: Hsla,
    pub control_border: Hsla,
    pub control_hover: Hsla,
    pub control_text: Hsla,
    pub line_width: f32,
    pub point_radius: f32,
    pub polygon_opacity: f32,
    pub fit_padding: f32,
}

impl Default for MapStyle {
    fn default() -> Self {
        Self {
            background: rgb(0xfafafa).into(),
            control_background: rgb(0xfafafa).into(),
            control_border: rgb(0xc9c9ca).into(),
            control_hover: rgb(0xdfdfe0).into(),
            control_text: rgb(0x242529).into(),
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
    controls_visible: bool,
    symbology: BTreeMap<LayerId, LayerSymbology>,
    images: ImageCache,
    render_cache: RenderCache,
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
            controls_visible: true,
            symbology: BTreeMap::new(),
            images: ImageCache::default(),
            render_cache: RenderCache::default(),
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
        self.symbology.clear();
        self.render_cache.borrow_mut().clear();
        self.fit_pending.set(true);
        cx.notify();
    }

    pub fn set_crs(&mut self, target_crs: &str, cx: &mut Context<Self>) -> Result<(), MapError> {
        self.render_cache.borrow_mut().clear();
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
        self.render_cache.borrow_mut().remove(&id);
        self.change_tree(cx, |tree| tree.update_layer(id, layer))
    }

    pub fn remove_layer(
        &mut self,
        id: LayerId,
        cx: &mut Context<Self>,
    ) -> Result<(), LayerTreeError> {
        self.symbology.remove(&id);
        self.render_cache.borrow_mut().remove(&id);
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

    /// Show the built-in zoom and fit controls. Host toolbars can hide them
    /// and call `zoom_by` and `fit` directly.
    pub fn set_controls_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.controls_visible = visible;
        cx.notify();
    }

    pub fn layer_symbology(&self, id: LayerId) -> Option<&LayerSymbology> {
        self.symbology.get(&id)
    }

    pub fn set_layer_symbology(
        &mut self,
        id: LayerId,
        symbology: LayerSymbology,
        cx: &mut Context<Self>,
    ) {
        self.symbology.insert(id, symbology);
        self.render_cache.borrow_mut().remove(&id);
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
        let view = cx.weak_entity();
        let layer_styles = self.symbology.clone();
        let images = Rc::clone(&self.images);
        let render_cache = Rc::clone(&self.render_cache);
        let viewport = Rc::clone(&self.viewport);
        let canvas_bounds = Rc::clone(&self.canvas_bounds);
        let fit_pending = Rc::clone(&self.fit_pending);
        let style = self.style;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(style.background)
            .text_color(style.control_text)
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
                            move |bounds, viewport, window, cx| {
                                let visible = viewport.visible_bounds(bounds);
                                for (layer_index, (layer_id, _)) in
                                    paint_tree.visible_layer_entries().into_iter().enumerate()
                                {
                                    let color = Color::new(
                                        ((PALETTE[layer_index % PALETTE.len()] >> 16) & 0xff) as u8,
                                        ((PALETTE[layer_index % PALETTE.len()] >> 8) & 0xff) as u8,
                                        (PALETTE[layer_index % PALETTE.len()] & 0xff) as u8,
                                    );
                                    let symbology = layer_styles
                                        .get(&layer_id)
                                        .cloned()
                                        .unwrap_or_else(|| LayerSymbology::new(color));
                                    paint_layer(
                                        layer_id,
                                        &paint_tree,
                                        &view,
                                        visible,
                                        &symbology,
                                        viewport,
                                        bounds,
                                        &images,
                                        &render_cache,
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )
                        .size_full(),
                    )
                    .when(self.controls_visible, |map| {
                        map.child(
                            div()
                                .absolute()
                                .right_3()
                                .bottom_3()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(button("+", cx, |this, cx| this.zoom_by(1.25, cx), style))
                                .child(button("-", cx, |this, cx| this.zoom_by(0.8, cx), style))
                                .child(button("Fit", cx, |this, cx| this.fit(cx), style)),
                        )
                    })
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
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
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
    style: MapStyle,
) -> impl IntoElement {
    div()
        .id(label)
        .debug_selector(|| label.to_string())
        .w_8()
        .h_7()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(style.control_border)
        .bg(style.control_background)
        .shadow_md()
        .text_xs()
        .text_color(style.control_text)
        .hover(|element| element.bg(style.control_hover))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
}
