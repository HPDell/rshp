use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use gpui::{
    AnyElement, Context, Decorations, Entity, FocusHandle, KeyDownEvent, MouseButton,
    PathPromptOptions, Render, SharedString, Window, div, prelude::*, px,
};
use rshp::{
    CrsInfo, GroupId, LayerId, LayerTree, LayerTreeNode, LoadOptions, MapError, MapView,
    VectorDataset,
};

use crate::{
    crs::{CrsDatabase, CrsEntry},
    symbology::SymbologyEditor,
    theme::*,
};

const CRS_PAGE_SIZE: usize = 8;
const ATTRIBUTE_PAGE_SIZE: usize = 10;
const MAX_RECENT_FILES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AppMenu {
    File,
    View,
    Help,
}

pub struct RshperApp {
    pub(crate) map: Entity<MapView>,
    open_menu: Option<AppMenu>,
    recent_files: Vec<PathBuf>,
    recent_files_path: Option<PathBuf>,
    recent_open: bool,
    add_recent_open: bool,
    about_open: bool,
    about_focus: FocusHandle,
    crs: Option<CrsInfo>,
    crs_database: CrsDatabase,
    crs_picker_open: bool,
    crs_query: String,
    crs_page: usize,
    crs_focus: FocusHandle,
    pub(crate) selected_layer: Option<LayerId>,
    attributes_open: bool,
    attribute_page: usize,
    layers_panel_open: bool,
    collapsed_groups: HashSet<GroupId>,
    pub(crate) symbology_editor: SymbologyEditor,
    current_file: Option<PathBuf>,
    loading: bool,
    pub(crate) error: Option<String>,
}

impl RshperApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_recent_files_path(cx, recent_files_path())
    }

    fn with_recent_files_path(cx: &mut Context<Self>, recent_files_path: Option<PathBuf>) -> Self {
        let recent_files = recent_files_path
            .as_deref()
            .map(load_recent_files)
            .unwrap_or_default();
        let (crs_database, error) = match CrsDatabase::load() {
            Ok(database) => (database, None),
            Err(error) => (CrsDatabase::default(), Some(error.to_string())),
        };
        let map = cx.new(|_| MapView::from_tree(LayerTree::new("No file")));
        map.update(cx, |map, cx| {
            let mut style = map.style();
            style.background = EDITOR.into();
            map.set_style(style, cx);
        });
        Self {
            map,
            open_menu: None,
            recent_files,
            recent_files_path,
            recent_open: false,
            add_recent_open: false,
            about_open: false,
            about_focus: cx.focus_handle(),
            crs: None,
            crs_database,
            crs_picker_open: false,
            crs_query: String::new(),
            crs_page: 0,
            crs_focus: cx.focus_handle(),
            selected_layer: None,
            attributes_open: false,
            attribute_page: 0,
            layers_panel_open: false,
            collapsed_groups: HashSet::new(),
            symbology_editor: SymbologyEditor::default(),
            current_file: None,
            loading: false,
            error,
        }
    }

    pub fn open_and_report(&mut self, path: impl AsRef<Path>, cx: &mut Context<Self>) {
        if let Err(error) = self.open_path(path, cx) {
            self.error = Some(error.to_string());
        }
        cx.notify();
    }

    fn open_path(
        &mut self,
        path: impl AsRef<Path>,
        cx: &mut Context<Self>,
    ) -> Result<(), MapError> {
        let path = path.as_ref();
        let (dataset, selected_crs) = load_dataset(path, self.crs.as_ref())?;
        self.apply_dataset(path, dataset, selected_crs, cx);
        Ok(())
    }

    fn open_async(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let current_crs = self.crs.clone();
        let task = cx
            .background_executor()
            .spawn(async move { load_dataset(&path, current_crs.as_ref()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok((dataset, selected_crs)) => {
                        let path = dataset.path.clone();
                        this.apply_dataset(&path, dataset, selected_crs, cx);
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add_layer_async(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let current_crs = self.crs.clone();
        let task = cx
            .background_executor()
            .spawn(async move { load_dataset(&path, current_crs.as_ref()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok((dataset, selected_crs)) => {
                        let path = dataset.path.clone();
                        if let Err(error) =
                            this.apply_added_dataset(&path, dataset, selected_crs, cx)
                        {
                            this.error = Some(error.to_string());
                        }
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_dataset(
        &mut self,
        path: &Path,
        dataset: VectorDataset,
        selected_crs: CrsInfo,
        cx: &mut Context<Self>,
    ) {
        let tree = tree_from_dataset(dataset);
        self.selected_layer = tree.layers().next().map(|node| node.id);
        self.layers_panel_open = tree.layers().count() > 1;
        self.attributes_open = false;
        self.attribute_page = 0;
        self.collapsed_groups.clear();
        self.map.update(cx, |map, cx| map.set_tree(tree, cx));
        self.crs = Some(selected_crs);
        self.remember_recent_file(path);
        self.current_file = Some(path.to_path_buf());
        self.loading = false;
        self.error = None;
    }

    fn apply_added_dataset(
        &mut self,
        path: &Path,
        dataset: VectorDataset,
        selected_crs: CrsInfo,
        cx: &mut Context<Self>,
    ) -> Result<(), rshp::LayerTreeError> {
        if self.map.read(cx).tree().layers().next().is_none() {
            self.apply_dataset(path, dataset, selected_crs, cx);
            return Ok(());
        }
        let mut first_added = None;
        self.map.update(cx, |map, cx| {
            let root = map.tree().root();
            for (index, layer) in dataset.layers.into_iter().enumerate() {
                let id = map.add_layer(root, layer, cx)?;
                map.set_layer_visible(id, index == 0, cx)?;
                if index == 0 {
                    first_added = Some(id);
                }
            }
            Ok::<(), rshp::LayerTreeError>(())
        })?;
        self.selected_layer = first_added;
        self.layers_panel_open = self.map.read(cx).tree().layers().count() > 1;
        self.attributes_open = false;
        self.attribute_page = 0;
        self.crs = Some(selected_crs);
        self.remember_recent_file(path);
        self.loading = false;
        self.error = None;
        Ok(())
    }

    fn remember_recent_file(&mut self, path: &Path) {
        self.recent_files.retain(|recent| recent != path);
        self.recent_files.insert(0, path.to_path_buf());
        self.recent_files.truncate(MAX_RECENT_FILES);
        if let Some(store) = &self.recent_files_path {
            save_recent_files(store, &self.recent_files);
        }
    }

    fn prompt_open(&mut self, cx: &mut Context<Self>) {
        self.prompt_file(false, cx);
    }

    fn prompt_add_layer(&mut self, cx: &mut Context<Self>) {
        self.prompt_file(true, cx);
    }

    fn prompt_file(&mut self, add_layer: bool, cx: &mut Context<Self>) {
        let prompt = if add_layer {
            "Add vector layer"
        } else {
            "Open vector data"
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    this.update(cx, |this, cx| {
                        if add_layer {
                            this.add_layer_async(path, cx);
                        } else {
                            this.open_async(path, cx);
                        }
                    })
                    .ok();
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                this.update(cx, |this, cx| {
                    this.error = Some(error.to_string());
                    cx.notify();
                })
                .ok();
            }
            Err(error) => {
                this.update(cx, |this, cx| {
                    this.error = Some(error.to_string());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn set_crs(&mut self, definition: &str, label: &str, cx: &mut Context<Self>) -> bool {
        let next = CrsInfo {
            definition: definition.into(),
            label: label.into(),
        };
        if self.map.read(cx).tree().layers().count() == 0 {
            self.crs = Some(next);
            self.error = None;
            cx.notify();
            return true;
        }
        let success = match self.map.update(cx, |map, cx| map.set_crs(definition, cx)) {
            Ok(()) => {
                self.crs = Some(next);
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        };
        cx.notify();
        success
    }

    fn open_crs_picker(&mut self, cx: &mut Context<Self>) {
        self.crs_picker_open = true;
        self.crs_query.clear();
        self.crs_page = 0;
        cx.notify();
    }

    fn select_crs(&mut self, entry: CrsEntry, cx: &mut Context<Self>) {
        if self.set_crs(&entry.info.definition, &entry.info.label, cx) {
            self.crs_picker_open = false;
        }
        cx.notify();
    }

    fn handle_crs_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "backspace" => {
                self.crs_query.pop();
                self.crs_page = 0;
            }
            "escape" => self.crs_picker_open = false,
            _ => {
                if let Some(text) = &event.keystroke.key_char {
                    self.crs_query
                        .extend(text.chars().filter(|character| !character.is_control()));
                    self.crs_page = 0;
                }
            }
        }
        cx.notify();
    }

    fn render_crs_picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let total = self.crs_database.search(&self.crs_query).count();
        let page_count = total.div_ceil(CRS_PAGE_SIZE).max(1);
        self.crs_page = self.crs_page.min(page_count - 1);
        let page = self.crs_page;
        let entries = self
            .crs_database
            .search(&self.crs_query)
            .skip(page * CRS_PAGE_SIZE)
            .take(CRS_PAGE_SIZE)
            .cloned()
            .collect::<Vec<_>>();
        let query = if self.crs_query.is_empty() {
            "Type a CRS code, name, area, or projection".to_string()
        } else {
            self.crs_query.clone()
        };
        let mut rows = Vec::new();
        for entry in entries {
            let title = format!(
                "{} | {}{}",
                entry.info.label,
                entry.name,
                if entry.deprecated {
                    " (deprecated)"
                } else {
                    ""
                }
            );
            let subtitle = entry
                .projection
                .clone()
                .or_else(|| entry.area.clone())
                .unwrap_or_default();
            rows.push(
                div()
                    .id(SharedString::from(format!("crs-{}", entry.info.label)))
                    .debug_selector(|| format!("crs-{}", entry.info.label))
                    .flex()
                    .flex_col()
                    .px_2()
                    .py_0()
                    .rounded_sm()
                    .hover(|style| style.bg(HOVER))
                    .child(title)
                    .child(div().text_xs().text_color(MUTED).child(subtitle))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_crs(entry.clone(), cx);
                    })),
            );
        }

        div()
            .track_focus(&self.crs_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.handle_crs_key(event, cx);
            }))
            .w(px(640.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(BORDER)
            .shadow_lg()
            .bg(PANEL)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(|| "crs-search".into())
                            .flex_1()
                            .px_2()
                            .py_0()
                            .rounded_sm()
                            .border_1()
                            .border_color(ACCENT)
                            .bg(TOOLBAR)
                            .text_color(if self.crs_query.is_empty() {
                                PLACEHOLDER
                            } else {
                                TEXT
                            })
                            .child(query),
                    )
                    .child(format!(
                        "{} of {} CRS entries",
                        total,
                        self.crs_database.len()
                    ))
                    .child(
                        div()
                            .id("crs-close")
                            .px_2()
                            .py_0()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.crs_picker_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().flex().flex_col().gap_1().children(rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("crs-previous")
                            .debug_selector(|| "crs-previous".into())
                            .px_2()
                            .py_0()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Previous")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.crs_page = this.crs_page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("Page {} / {}", page + 1, page_count))
                    .child(
                        div()
                            .id("crs-next")
                            .debug_selector(|| "crs-next".into())
                            .px_2()
                            .py_0()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Next")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.crs_page = (this.crs_page + 1).min(page_count - 1);
                                cx.notify();
                            })),
                    ),
            )
    }

    fn toggle_layers_panel(&mut self, cx: &mut Context<Self>) {
        self.layers_panel_open = !self.layers_panel_open;
        cx.notify();
    }

    fn toggle_group_collapsed(&mut self, id: GroupId, cx: &mut Context<Self>) {
        if !self.collapsed_groups.remove(&id) {
            self.collapsed_groups.insert(id);
        }
        cx.notify();
    }

    fn toggle_group_visible(&mut self, id: GroupId, visible: bool, cx: &mut Context<Self>) {
        let result = self
            .map
            .update(cx, |map, cx| map.set_group_visible(id, visible, cx));
        if let Err(error) = result {
            self.error = Some(error.to_string());
        }
        cx.notify();
    }

    fn render_layers_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let children = self
            .map
            .read(cx)
            .tree()
            .group(self.map.read(cx).tree().root())
            .map(|group| group.children().to_vec())
            .unwrap_or_default();
        let nodes = children
            .into_iter()
            .map(|node| self.render_layer_node(node, 0, true, cx))
            .collect::<Vec<_>>();

        div()
            .w_56()
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(BORDER)
            .bg(TOOLBAR)
            .child(
                div()
                    .h_8()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .border_b_1()
                    .border_color(BORDER_VARIANT)
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Layers"),
                    )
                    .child(
                        div()
                            .id("layers-close")
                            .debug_selector(|| "layers-close".into())
                            .text_xs()
                            .text_color(MUTED)
                            .child("Hide")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_layers_panel(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("layer-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .children(nodes),
            )
    }

    fn render_layer_node(
        &mut self,
        node: LayerTreeNode,
        depth: usize,
        parent_visible: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            LayerTreeNode::Group(id) => {
                let (name, visible, children) = self
                    .map
                    .read(cx)
                    .tree()
                    .group(id)
                    .map(|group| (group.name.clone(), group.visible, group.children().to_vec()))
                    .unwrap_or_default();
                let effective_visible = parent_visible && visible;
                let collapsed = self.collapsed_groups.contains(&id);
                let child_nodes = if collapsed {
                    Vec::new()
                } else {
                    children
                        .into_iter()
                        .map(|child| {
                            self.render_layer_node(child, depth + 1, effective_visible, cx)
                        })
                        .collect::<Vec<_>>()
                };
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .pl(px(8.0 + depth as f32 * 16.0))
                            .py_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("group-toggle-{}", id.0)))
                                    .debug_selector(|| format!("group-toggle-{}", id.0))
                                    .w_3()
                                    .child(if collapsed { "+" } else { "-" })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_group_collapsed(id, cx);
                                    })),
                            )
                            .child(checkbox(
                                effective_visible,
                                format!("group-visible-{}", id.0),
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_group_visible(id, !visible, cx);
                                }),
                            ))
                            .child(name),
                    )
                    .children(child_nodes)
                    .into_any()
            }
            LayerTreeNode::Layer(id) => {
                let (name, visible) = self
                    .map
                    .read(cx)
                    .tree()
                    .layer_node(id)
                    .map(|node| (node.data.name.clone(), node.visible))
                    .unwrap_or_default();
                let selected = self.selected_layer == Some(id);
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl(px(8.0 + depth as f32 * 16.0))
                    .py_0()
                    .rounded_sm()
                    .bg(if selected { INFO_BACKGROUND } else { TOOLBAR })
                    .child(checkbox(
                        parent_visible && visible,
                        format!("layer-{}", id.0),
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_layer(id, !visible, cx);
                        }),
                    ))
                    .child(
                        div()
                            .id(("layer-name", id.0))
                            .debug_selector(|| format!("layer-select-{}", id.0))
                            .flex_1()
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_layer(id, cx);
                            })),
                    )
                    .into_any()
            }
        }
    }

    fn toggle_attributes(&mut self, cx: &mut Context<Self>) {
        if self.selected_layer.is_none() {
            self.selected_layer = self.map.read(cx).tree().layers().next().map(|node| node.id);
        }
        self.attributes_open = !self.attributes_open;
        self.attribute_page = 0;
        cx.notify();
    }

    fn select_layer(&mut self, id: LayerId, cx: &mut Context<Self>) {
        self.selected_layer = Some(id);
        self.attributes_open = true;
        self.attribute_page = 0;
        cx.notify();
    }

    fn render_attributes(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.selected_layer.and_then(|id| {
            let layer = self.map.read(cx).tree().layer(id)?;
            let fields = layer
                .features
                .first()
                .map(|feature| {
                    feature
                        .attributes
                        .iter()
                        .map(|attribute| attribute.name.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            Some((layer.name.clone(), fields, layer.features.len()))
        });
        let (layer_name, fields, total) =
            selected.unwrap_or_else(|| ("No layer selected".into(), Vec::new(), 0));
        let page_count = total.div_ceil(ATTRIBUTE_PAGE_SIZE).max(1);
        self.attribute_page = self.attribute_page.min(page_count - 1);
        let page = self.attribute_page;
        let features = self
            .selected_layer
            .and_then(|id| self.map.read(cx).tree().layer(id))
            .map(|layer| {
                layer
                    .features
                    .iter()
                    .skip(page * ATTRIBUTE_PAGE_SIZE)
                    .take(ATTRIBUTE_PAGE_SIZE)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let mut header_cells = Vec::new();
        for field in &fields {
            header_cells.push(
                div()
                    .w_48()
                    .flex_shrink_0()
                    .px_2()
                    .py_0()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(field.clone()),
            );
        }
        let mut rows = Vec::new();
        for (row_index, feature) in features.into_iter().enumerate() {
            let feature_index = page * ATTRIBUTE_PAGE_SIZE + row_index;
            let row_id = feature.id.unwrap_or(feature_index as u64);
            let mut cells = Vec::new();
            for (attribute_index, attribute) in feature.attributes.iter().enumerate() {
                let field = fields
                    .get(attribute_index)
                    .cloned()
                    .unwrap_or_else(|| attribute.name.clone());
                cells.push(
                    div()
                        .debug_selector(|| format!("attribute-cell-{row_id}-{field}"))
                        .w_48()
                        .flex_shrink_0()
                        .px_2()
                        .py_0()
                        .child(attribute.value.to_string()),
                );
            }
            rows.push(
                div()
                    .debug_selector(|| format!("attribute-row-{row_id}"))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(BORDER_VARIANT)
                    .child(
                        div()
                            .w_24()
                            .flex_shrink_0()
                            .px_2()
                            .py_0()
                            .child(row_id.to_string()),
                    )
                    .children(cells),
            );
        }

        div()
            .h_80()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(BORDER)
            .bg(TOOLBAR)
            .child(
                div()
                    .h_8()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .border_b_1()
                    .border_color(BORDER_VARIANT)
                    .child(format!("Attributes | {layer_name} | {total} features"))
                    .child(
                        div()
                            .id("attributes-close")
                            .debug_selector(|| "attributes-close".into())
                            .px_2()
                            .py_0()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Hide")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attributes_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("attributes-table")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .child(
                        div()
                            .min_w_full()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(BORDER)
                            .bg(PANEL)
                            .child(
                                div()
                                    .w_24()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_0()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("FID"),
                            )
                            .children(header_cells),
                    )
                    .children(rows),
            )
            .child(
                div()
                    .h_6()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .child(
                        div()
                            .id("attributes-previous")
                            .debug_selector(|| "attributes-previous".into())
                            .px_2()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Previous")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attribute_page = this.attribute_page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("Page {} / {}", page + 1, page_count))
                    .child(
                        div()
                            .id("attributes-next")
                            .debug_selector(|| "attributes-next".into())
                            .px_2()
                            .rounded_sm()
                            .hover(|style| style.bg(HOVER))
                            .child("Next")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.attribute_page = (this.attribute_page + 1).min(page_count - 1);
                                cx.notify();
                            })),
                    ),
            )
    }

    fn toggle_layer(&mut self, id: LayerId, visible: bool, cx: &mut Context<Self>) {
        let result = self
            .map
            .update(cx, |map, cx| map.set_layer_visible(id, visible, cx));
        if let Err(error) = result {
            self.error = Some(error.to_string());
        }
        cx.notify();
    }
}

impl Render for RshperApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = if self.loading {
            "Loading vector data...".into()
        } else {
            self.error.clone().unwrap_or_else(|| {
                self.current_file
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "Open a vector file to begin".into())
            })
        };
        let crs_status = self
            .crs
            .as_ref()
            .map(|crs| crs.label.clone())
            .unwrap_or_else(|| "None".into());
        let titlebar = if matches!(window.window_decorations(), Decorations::Client { .. }) {
            Some(render_titlebar(window))
        } else {
            None
        };
        let menu_top = if titlebar.is_some() {
            px(64.0)
        } else {
            px(32.0)
        };
        let menu_dropdown = self
            .open_menu
            .map(|menu| self.render_dropdown(menu, menu_top, cx));
        if self.crs_picker_open {
            self.crs_focus.focus(window);
        }
        let crs_picker = if self.crs_picker_open {
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt_16()
                    .child(self.render_crs_picker(cx)),
            )
        } else {
            None
        };
        let symbology_editor = if self.symbology_editor.open {
            Some(self.render_symbology_editor(cx))
        } else {
            None
        };
        let about = if self.about_open {
            self.about_focus.focus(window);
            Some(render_about(cx, &self.about_focus.clone()))
        } else {
            None
        };
        let attributes = if self.attributes_open {
            Some(self.render_attributes(cx))
        } else {
            None
        };
        let layers_panel = if self.layers_panel_open {
            Some(self.render_layers_panel(cx))
        } else {
            None
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(BACKGROUND)
            .text_color(TEXT)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.open_menu.take().is_some() {
                        this.recent_open = false;
                        this.add_recent_open = false;
                        cx.notify();
                    }
                }),
            )
            .children(titlebar)
            .child(self.render_menu_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .children(layers_panel)
                    .child(div().flex_1().min_w_0().child(self.map.clone()))
                    .children(symbology_editor),
            )
            .children(attributes)
            .child(
                div()
                    .h_6()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_2()
                    .text_xs()
                    .text_color(MUTED)
                    .border_t_1()
                    .border_color(BORDER)
                    .bg(TOOLBAR)
                    .child(div().flex_1().min_w_0().overflow_hidden().child(status))
                    .child(
                        div()
                            .id("status-crs")
                            .debug_selector(|| "status-crs".into())
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .px_2()
                            .rounded_sm()
                            .text_color(TEXT)
                            .hover(|style| style.bg(HOVER))
                            .child(crs_status)
                            .on_click(cx.listener(|this, _, _, cx| this.open_crs_picker(cx))),
                    ),
            )
            .children(crs_picker)
            .children(about)
            .children(menu_dropdown)
    }
}

impl RshperApp {
    fn render_menu_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .relative()
            .h_8()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_b_1()
            .border_color(BORDER)
            .bg(TOOLBAR)
            .child(self.top_menu_button(AppMenu::File, cx))
            .child(self.top_menu_button(AppMenu::View, cx))
            .child(self.top_menu_button(AppMenu::Help, cx))
            .into_any()
    }

    fn top_menu_button(&mut self, menu: AppMenu, cx: &mut Context<Self>) -> AnyElement {
        let label = match menu {
            AppMenu::File => "File",
            AppMenu::View => "View",
            AppMenu::Help => "Help",
        };
        div()
            .id(SharedString::from(format!("menu-{label}")))
            .debug_selector(|| format!("menu-{label}"))
            .px_2()
            .py_0()
            .rounded_sm()
            .text_xs()
            .bg(if self.open_menu == Some(menu) {
                SELECTED
            } else {
                TOOLBAR
            })
            .hover(|style| style.bg(HOVER))
            .child(label)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_menu = (this.open_menu != Some(menu)).then_some(menu);
                this.recent_open = false;
                this.add_recent_open = false;
                cx.notify();
            }))
            .into_any()
    }

    fn render_dropdown(
        &mut self,
        menu: AppMenu,
        top: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left = match menu {
            AppMenu::File => px(0.0),
            AppMenu::View => px(48.0),
            AppMenu::Help => px(96.0),
        };
        let dropdown = div()
            .absolute()
            .top(top)
            .left(left)
            .w_64()
            .flex()
            .flex_col()
            .rounded_sm()
            .border_1()
            .border_color(BORDER)
            .shadow_lg()
            .bg(TOOLBAR)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match menu {
            AppMenu::File => dropdown
                .child(menu_item(
                    "Open",
                    "file-open",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.prompt_open(cx);
                    }),
                ))
                .child(menu_item(
                    "Open Recent",
                    "file-recent",
                    cx.listener(|this, _, _, cx| {
                        this.recent_open = !this.recent_open;
                        this.add_recent_open = false;
                        cx.notify();
                    }),
                ))
                .children(self.recent_file_items(false, cx))
                .child(menu_separator())
                .child(menu_item(
                    "Add",
                    "file-add",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.prompt_add_layer(cx);
                    }),
                ))
                .child(menu_item(
                    "Add Recent",
                    "file-add-recent",
                    cx.listener(|this, _, _, cx| {
                        this.add_recent_open = !this.add_recent_open;
                        this.recent_open = false;
                        cx.notify();
                    }),
                ))
                .children(self.recent_file_items(true, cx))
                .child(menu_separator())
                .child(menu_item(
                    "Quit",
                    "file-quit",
                    cx.listener(|_, _, _, cx| cx.quit()),
                )),
            AppMenu::View => dropdown
                .child(menu_item(
                    "Layers",
                    "menu-Layers",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.toggle_layers_panel(cx);
                    }),
                ))
                .child(menu_item(
                    "Attributes",
                    "menu-Attributes",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.toggle_attributes(cx);
                    }),
                ))
                .child(menu_item(
                    "Symbology",
                    "menu-Symbology",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.toggle_symbology_editor(cx);
                    }),
                ))
                .child(menu_separator())
                .child(menu_item(
                    "CRS",
                    "menu-CRS",
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        this.open_crs_picker(cx);
                    }),
                )),
            AppMenu::Help => dropdown.child(menu_item(
                "About",
                "help-about",
                cx.listener(|this, _, _, cx| {
                    this.open_menu = None;
                    this.about_open = true;
                    cx.notify();
                }),
            )),
        }
        .into_any()
    }

    fn recent_file_items(&self, add: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let expanded = if add {
            self.add_recent_open
        } else {
            self.recent_open
        };
        if !expanded {
            return Vec::new();
        }
        let prefix = if add { "add-recent" } else { "recent" };
        let mut items = self
            .recent_files
            .clone()
            .into_iter()
            .map(|path| {
                let label = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let selector = format!("{prefix}-{}", path.display());
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(|| selector)
                    .px_2()
                    .py_0()
                    .pl_6()
                    .text_xs()
                    .hover(|style| style.bg(HOVER))
                    .child(label)
                    .child(
                        div()
                            .text_xs()
                            .text_color(MUTED)
                            .child(path.display().to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_menu = None;
                        this.recent_open = false;
                        this.add_recent_open = false;
                        if add {
                            this.add_layer_async(path.clone(), cx);
                        } else {
                            this.open_async(path.clone(), cx);
                        }
                    }))
                    .into_any()
            })
            .collect::<Vec<_>>();
        if items.is_empty() {
            items.push(
                div()
                    .px_2()
                    .pl_6()
                    .text_xs()
                    .text_color(MUTED)
                    .child("No recent files")
                    .into_any(),
            );
        }
        items
    }
}

fn menu_item(
    label: &'static str,
    selector: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(selector)
        .debug_selector(|| selector.into())
        .px_2()
        .py_0()
        .text_xs()
        .hover(|style| style.bg(HOVER))
        .child(label)
        .on_click(on_click)
        .into_any()
}

fn menu_separator() -> AnyElement {
    div()
        .h_px()
        .border_b_1()
        .border_color(BORDER_VARIANT)
        .into_any()
}

fn render_about(cx: &mut Context<RshperApp>, focus: &FocusHandle) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::rgba(0x00000033))
        .id("about-backdrop")
        .on_click(cx.listener(|this, _, _, cx| {
            this.about_open = false;
            cx.notify();
        }))
        .child(
            div()
                .w(px(420.0))
                .flex()
                .flex_col()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(BORDER)
                .bg(TOOLBAR)
                .p_4()
                .shadow_lg()
                .track_focus(focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.about_open = false;
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("rshper"),
                )
                .child(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .child("A fast vector data viewer built with Rust and GPUI.")
                .child("GDAL / GEOS / PROJ / rshp")
                .child("https://github.com/HPDell/rshp")
                .child(
                    div()
                        .id("about-close")
                        .debug_selector(|| "about-close".into())
                        .px_2()
                        .py_0()
                        .rounded_sm()
                        .border_1()
                        .border_color(BORDER)
                        .child("Close")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.about_open = false;
                            cx.notify();
                        })),
                ),
        )
        .into_any()
}

fn render_titlebar(window: &Window) -> impl IntoElement + use<> {
    let maximize_label = if window.is_maximized() { "❐" } else { "□" };
    div()
        .id("window-titlebar")
        .h_8()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(BORDER)
        .bg(PANEL)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .on_click(|event, window, _| {
            if event.is_right_click() {
                window.show_window_menu(event.position());
            }
        })
        .child(
            div()
                .flex_1()
                .px_2()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("rshper"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .h_full()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(window_button("−", "window-minimize", |window| {
                    window.minimize_window();
                }))
                .child(window_button(maximize_label, "window-maximize", |window| {
                    window.zoom_window();
                }))
                .child(window_button("×", "window-close", |window| {
                    window.remove_window();
                })),
        )
}

fn window_button(
    label: &'static str,
    selector: &'static str,
    on_click: impl Fn(&mut Window) + 'static,
) -> impl IntoElement {
    div()
        .id(selector)
        .debug_selector(|| selector.into())
        .w_10()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .hover(|style| style.bg(HOVER))
        .child(label)
        .on_click(move |_, window, _| on_click(window))
}

fn checkbox<F>(checked: bool, selector: String, on_click: F) -> impl IntoElement + use<F>
where
    F: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(|| selector)
        .w_3()
        .h_3()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(MUTED)
        .bg(if checked { ACCENT } else { TOOLBAR })
        .text_xs()
        .text_color(TOOLBAR)
        .child(if checked { "✓" } else { "" })
        .on_click(on_click)
}

fn recent_files_path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|config| config.join("rshper").join("recent-files"))
}

fn load_recent_files(path: &Path) -> Vec<PathBuf> {
    fs::read_to_string(path)
        .map(|contents| {
            contents
                .lines()
                .filter(|line| !line.is_empty())
                .take(MAX_RECENT_FILES)
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

fn save_recent_files(path: &Path, recent_files: &[PathBuf]) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let contents = recent_files
        .iter()
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = fs::write(path, contents);
}

fn load_dataset(
    path: &Path,
    current_crs: Option<&CrsInfo>,
) -> Result<(VectorDataset, CrsInfo), MapError> {
    let target = target_for_open(current_crs, path)?;
    let dataset = VectorDataset::open_with_options(
        path,
        LoadOptions {
            target_crs: target.definition.clone(),
            ..LoadOptions::default()
        },
    )?;
    let selected = if current_crs.is_none() {
        dataset.layers[0].source_crs.clone()
    } else {
        target
    };
    Ok((dataset, selected))
}

fn target_for_open(current: Option<&CrsInfo>, path: &Path) -> Result<CrsInfo, MapError> {
    match current {
        Some(current) => Ok(current.clone()),
        None => VectorDataset::crs_info(path, None),
    }
}

fn tree_from_dataset(dataset: VectorDataset) -> LayerTree {
    let mut tree = LayerTree::from_dataset(dataset);
    let ids = tree.layers().map(|node| node.id).collect::<Vec<_>>();
    for (index, id) in ids.into_iter().enumerate() {
        tree.set_layer_visible(id, index == 0)
            .expect("the layer was just inserted");
    }
    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use rshp::symbology::{PointShape, Scale, SymbolValue};

    #[test]
    fn first_open_uses_first_layer_crs() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let target = target_for_open(None, &path).unwrap();
        assert_eq!(target.label, "EPSG:4326");
        assert!(target.definition.contains("WGS 84"));

        let selected = CrsInfo {
            definition: "EPSG:3857".into(),
            label: "EPSG:3857".into(),
        };
        assert_eq!(target_for_open(Some(&selected), &path).unwrap(), selected);
    }

    #[test]
    fn dataset_tree_has_only_first_layer_visible_and_no_groups() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let mut dataset = VectorDataset::open(path).unwrap();
        let second = dataset.layers[0].clone();
        dataset.layers.push(second);
        let tree = tree_from_dataset(dataset);

        assert_eq!(tree.layers().count(), 2);
        assert_eq!(tree.groups().count(), 1);
        assert_eq!(tree.visible_layers().len(), 1);
        assert_eq!(tree.visible_layers()[0].name, "demo");
        assert_eq!(tree.group(tree.root()).unwrap().children().len(), 2);
    }

    #[gpui::test]
    fn layer_and_crs_controls(cx: &mut TestAppContext) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(path, cx);
            app
        });
        assert_eq!(
            cx.read(|cx| view.read(cx).crs.as_ref().unwrap().label.clone()),
            "EPSG:4326"
        );

        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let layers_menu = cx.debug_bounds("menu-Layers").expect("layers menu");
        cx.simulate_click(layers_menu.center(), Default::default());
        let layer = cx.debug_bounds("layer-1").expect("layer button");
        cx.simulate_click(layer.center(), Default::default());
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            0
        );
        cx.simulate_click(layer.center(), Default::default());
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            1
        );

        let crs_status = cx.debug_bounds("status-crs").expect("status bar CRS");
        cx.simulate_click(crs_status.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).crs_picker_open));

        let next = cx.debug_bounds("crs-next").expect("next page");
        cx.simulate_click(next.center(), Default::default());
        assert_eq!(cx.read(|cx| view.read(cx).crs_page), 1);
        let previous = cx.debug_bounds("crs-previous").expect("previous page");
        cx.simulate_click(previous.center(), Default::default());
        assert_eq!(cx.read(|cx| view.read(cx).crs_page), 0);

        cx.simulate_keystrokes("3 8 5 7");
        assert_eq!(cx.read(|cx| view.read(cx).crs_query.clone()), "3857");
        let crs = cx.debug_bounds("crs-EPSG:3857").expect("CRS result");
        cx.simulate_click(crs.center(), Default::default());
        assert_eq!(
            cx.read(|cx| view.read(cx).crs.as_ref().unwrap().label.clone()),
            "EPSG:3857"
        );
        assert!(!cx.read(|cx| view.read(cx).crs_picker_open));
        assert_eq!(
            cx.read(|cx| {
                view.read(cx)
                    .map
                    .read(cx)
                    .tree()
                    .metadata()
                    .unwrap()
                    .target_crs
                    .clone()
            }),
            "EPSG:3857"
        );
        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-CRS").expect("CRS menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).crs_picker_open));
        cx.simulate_keystrokes("escape");
        assert!(!cx.read(|cx| view.read(cx).crs_picker_open));
    }

    #[gpui::test]
    fn attribute_table_controls(cx: &mut TestAppContext) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(path, cx);
            app
        });

        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-Attributes").expect("attributes menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).attributes_open));
        assert!(cx.debug_bounds("attribute-cell-0-name").is_some());
        assert!(cx.debug_bounds("attribute-cell-0-note").is_some());

        let next = cx.debug_bounds("attributes-next").expect("next attributes");
        cx.simulate_click(next.center(), Default::default());
        assert_eq!(cx.read(|cx| view.read(cx).attribute_page), 1);
        assert!(cx.debug_bounds("attribute-cell-11-name").is_some());

        let previous = cx
            .debug_bounds("attributes-previous")
            .expect("previous attributes");
        cx.simulate_click(previous.center(), Default::default());
        assert_eq!(cx.read(|cx| view.read(cx).attribute_page), 0);

        let close = cx
            .debug_bounds("attributes-close")
            .expect("close attributes");
        cx.simulate_click(close.center(), Default::default());
        assert!(!cx.read(|cx| view.read(cx).attributes_open));
        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).attributes_open));

        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let layers_menu = cx.debug_bounds("menu-Layers").expect("layers menu");
        cx.simulate_click(layers_menu.center(), Default::default());
        let layer = cx.debug_bounds("layer-select-1").expect("select layer");
        cx.simulate_click(layer.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).attributes_open));
        assert_eq!(cx.read(|cx| view.read(cx).selected_layer).unwrap().0, 1);
    }

    #[gpui::test]
    fn symbology_controls(cx: &mut TestAppContext) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(path, cx);
            app
        });

        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-Symbology").expect("symbology menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).symbology_editor.open));

        let enable_pattern = cx.debug_bounds("enable-Pattern").expect("pattern checkbox");
        cx.simulate_click(enable_pattern.center(), Default::default());
        assert!(!cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .enabled
                .contains(&crate::symbology::SymbologyTab::Pattern)
        }));
        cx.simulate_click(enable_pattern.center(), Default::default());
        assert!(cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .enabled
                .contains(&crate::symbology::SymbologyTab::Pattern)
        }));

        let continuous = cx
            .debug_bounds("Fill-mapping-Continuous")
            .expect("continuous mapping");
        cx.simulate_click(continuous.center(), Default::default());
        assert!(cx.debug_bounds("Fill-attribute-code").is_none());
        let attribute = cx
            .debug_bounds("Fill-attribute-select")
            .expect("Fill attribute dropdown");
        cx.simulate_click(attribute.center(), Default::default());
        let code = cx
            .debug_bounds("Fill-attribute-code")
            .expect("code attribute");
        cx.simulate_click(code.center(), Default::default());
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            match &style.points.fill {
                SymbolValue::Mapped(scale @ Scale::Continuous { .. }) => {
                    scale.attribute() == "code"
                }
                _ => false,
            }
        }));

        let size = cx.debug_bounds("section-Size").expect("size tab");
        cx.simulate_click(size.center(), Default::default());
        let classified = cx
            .debug_bounds("Size-mapping-Classified")
            .expect("classified mapping");
        cx.simulate_click(classified.center(), Default::default());
        let attribute = cx
            .debug_bounds("Size-attribute-select")
            .expect("Size attribute dropdown");
        cx.simulate_click(attribute.center(), Default::default());
        let score = cx
            .debug_bounds("Size-attribute-score")
            .expect("score attribute");
        cx.simulate_click(score.center(), Default::default());
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            let size_uses_score = match &style.points.size {
                SymbolValue::Mapped(scale @ Scale::Classified { .. }) => {
                    scale.attribute() == "score"
                }
                _ => false,
            };
            let fill_still_uses_code = match &style.points.fill {
                SymbolValue::Mapped(scale) => scale.attribute() == "code",
                _ => false,
            };
            size_uses_score && fill_still_uses_code
        }));

        let shape_tab = cx.debug_bounds("section-Shape/Lty").expect("shape tab");
        cx.simulate_click(shape_tab.center(), Default::default());
        let square = cx.debug_bounds("shape-Square").expect("square shape");
        cx.simulate_click(square.center(), Default::default());
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            style.points.shape == SymbolValue::Constant(PointShape::Square)
        }));
        let hatch = cx.debug_bounds("pattern-hatch").expect("hatch pattern");
        cx.simulate_click(hatch.center(), Default::default());
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            style.polygons.pattern == SymbolValue::Constant(rshp::symbology::FillPattern::Hatch)
        }));

        let close = cx.debug_bounds("symbology-close").expect("close symbology");
        cx.simulate_click(close.center(), Default::default());
        assert!(!cx.read(|cx| view.read(cx).symbology_editor.open));
    }

    #[gpui::test]
    fn recent_files_menu_reopens_a_file(cx: &mut TestAppContext) {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let attributes = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(&attributes, cx);
            app.open_and_report(&demo, cx);
            app
        });

        let file_menu = cx.debug_bounds("menu-File").expect("File menu");
        cx.simulate_click(file_menu.center(), Default::default());
        assert!(cx.debug_bounds("file-open").is_some());
        assert!(cx.debug_bounds("file-add").is_some());
        assert!(cx.debug_bounds("file-add-recent").is_some());
        assert!(cx.debug_bounds("file-quit").is_some());
        let open = cx.debug_bounds("file-open").unwrap();
        let open_recent = cx.debug_bounds("file-recent").unwrap();
        let add = cx.debug_bounds("file-add").unwrap();
        let add_recent = cx.debug_bounds("file-add-recent").unwrap();
        let quit = cx.debug_bounds("file-quit").unwrap();
        assert!(open.origin.y < open_recent.origin.y);
        assert!(open_recent.origin.y < add.origin.y);
        assert!(add.origin.y < add_recent.origin.y);
        assert!(add_recent.origin.y < quit.origin.y);
        let recent_selector: &'static str =
            Box::leak(format!("recent-{}", attributes.display()).into_boxed_str());
        assert!(cx.debug_bounds(recent_selector).is_none());
        let recent = cx.debug_bounds("file-recent").expect("Open Recent menu");
        cx.simulate_click(recent.center(), Default::default());
        let path = cx.debug_bounds(recent_selector).expect("recent file");
        cx.simulate_click(path.center(), Default::default());
        cx.run_until_parked();

        assert_eq!(
            cx.read(|cx| view.read(cx).current_file.clone()),
            Some(attributes.clone())
        );
        assert_eq!(
            cx.read(|cx| view.read(cx).recent_files[0].clone()),
            attributes
        );
        assert!(cx.read(|cx| view.read(cx).open_menu.is_none()));
        assert!(cx.read(|cx| view.read(cx).error.is_none()));
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().layers().count()),
            1
        );
    }

    #[gpui::test]
    fn about_dialog_and_outside_click_close_menus(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| RshperApp::with_recent_files_path(cx, None));

        let file_menu = cx.debug_bounds("menu-File").expect("File menu");
        cx.simulate_click(file_menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).open_menu == Some(AppMenu::File)));
        cx.simulate_click(gpui::point(px(650.0), px(400.0)), Default::default());
        assert!(cx.read(|cx| view.read(cx).open_menu.is_none()));

        let help_menu = cx.debug_bounds("menu-Help").expect("Help menu");
        cx.simulate_click(help_menu.center(), Default::default());
        let about = cx.debug_bounds("help-about").expect("About menu");
        cx.simulate_click(about.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).about_open));
        let close = cx.debug_bounds("about-close").expect("close About");
        cx.simulate_click(close.center(), Default::default());
        assert!(!cx.read(|cx| view.read(cx).about_open));

        let help_menu = cx.debug_bounds("menu-Help").expect("Help menu");
        cx.simulate_click(help_menu.center(), Default::default());
        let about = cx.debug_bounds("help-about").expect("About menu");
        cx.simulate_click(about.center(), Default::default());
        cx.simulate_keystrokes("escape");
        assert!(!cx.read(|cx| view.read(cx).about_open));
    }

    #[test]
    fn recent_files_are_saved_and_loaded() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("rshper-recent-files-{}", std::process::id()));
        let files = vec![PathBuf::from("/tmp/demo.geojson")];
        save_recent_files(&path, &files);
        assert_eq!(load_recent_files(&path), files);
        fs::remove_file(path).unwrap();
    }

    #[gpui::test]
    fn add_layer_appends_all_layers_and_keeps_existing_layers(cx: &mut TestAppContext) {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let multi =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/multi.gpkg");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(&demo, cx);
            app
        });

        view.update(cx, |app, cx| app.add_layer_async(multi.clone(), cx));
        assert!(cx.read(|cx| view.read(cx).loading));
        cx.run_until_parked();

        assert!(cx.read(|cx| view.read(cx).error.is_none()));
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().layers().count()),
            3
        );
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            2
        );
        assert_eq!(cx.read(|cx| view.read(cx).selected_layer), Some(LayerId(2)));
        assert_eq!(cx.read(|cx| view.read(cx).current_file.clone()), Some(demo));
        assert_eq!(cx.read(|cx| view.read(cx).recent_files[0].clone()), multi);
        assert!(cx.read(|cx| view.read(cx).layers_panel_open));
    }

    #[gpui::test]
    fn add_recent_appends_instead_of_replacing(cx: &mut TestAppContext) {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let attributes = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(&demo, cx);
            app.open_and_report(&attributes, cx);
            app
        });

        let file_menu = cx.debug_bounds("menu-File").expect("File menu");
        cx.simulate_click(file_menu.center(), Default::default());
        let add_recent = cx.debug_bounds("file-add-recent").expect("Add Recent");
        cx.simulate_click(add_recent.center(), Default::default());
        let selector: &'static str =
            Box::leak(format!("add-recent-{}", demo.display()).into_boxed_str());
        let recent = cx.debug_bounds(selector).expect("recent file to add");
        cx.simulate_click(recent.center(), Default::default());
        cx.run_until_parked();

        assert!(cx.read(|cx| view.read(cx).error.is_none()));
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().layers().count()),
            2
        );
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            2
        );
        assert_eq!(
            cx.read(|cx| view.read(cx).current_file.clone()),
            Some(attributes)
        );
        assert_eq!(cx.read(|cx| view.read(cx).recent_files[0].clone()), demo);
    }

    #[gpui::test]
    fn async_file_loading(cx: &mut TestAppContext) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| RshperApp::with_recent_files_path(cx, None));
        view.update(cx, |app, cx| app.open_async(path, cx));
        assert!(cx.read(|cx| view.read(cx).loading));
        cx.run_until_parked();
        assert!(!cx.read(|cx| view.read(cx).loading));
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().feature_count()),
            5
        );
        assert!(cx.read(|cx| view.read(cx).error.is_none()));
    }

    #[gpui::test]
    fn multiple_layers_expand_tree_by_default(cx: &mut TestAppContext) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/multi.gpkg");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(path, cx);
            app
        });
        assert!(cx.read(|cx| view.read(cx).layers_panel_open));
        assert!(!cx.read(|cx| view.read(cx).attributes_open));
        assert!(cx.debug_bounds("layer-1").is_some());
        assert!(cx.debug_bounds("layer-2").is_some());
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            1
        );
    }

    #[gpui::test]
    fn layer_tree_controls(cx: &mut TestAppContext) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::with_recent_files_path(cx, None);
            app.open_and_report(path, cx);
            app
        });

        assert!(!cx.read(|cx| view.read(cx).layers_panel_open));
        assert!(!cx.read(|cx| view.read(cx).attributes_open));
        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-Layers").expect("layers menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).layers_panel_open));

        let close = cx.debug_bounds("layers-close").expect("close layer tree");
        cx.simulate_click(close.center(), Default::default());
        assert!(!cx.read(|cx| view.read(cx).layers_panel_open));
        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-Layers").expect("layers menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).layers_panel_open));
        assert!(cx.debug_bounds("layer-1").is_some());

        view.update(cx, |app, cx| {
            let root = app.map.read(cx).tree().root();
            let layer = app.map.read(cx).tree().layers().next().unwrap().id;
            let group = app
                .map
                .update(cx, |map, cx| map.add_group(root, "Group", cx))
                .unwrap();
            app.map
                .update(cx, |map, cx| map.attach_layer(group, layer, cx))
                .unwrap();
            cx.notify();
        });

        let toggle = cx.debug_bounds("group-toggle-2").expect("collapse group");
        cx.simulate_click(toggle.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).collapsed_groups.contains(&GroupId(2))));
        cx.simulate_click(toggle.center(), Default::default());
        assert!(!cx.read(|cx| view.read(cx).collapsed_groups.contains(&GroupId(2))));
        assert!(cx.debug_bounds("layer-1").is_some());

        let visible = cx
            .debug_bounds("group-visible-2")
            .expect("group visibility");
        cx.simulate_click(visible.center(), Default::default());
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            0
        );
        cx.simulate_click(visible.center(), Default::default());
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().visible_layers().len()),
            1
        );
    }
}
