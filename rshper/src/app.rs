use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AnyElement, Context, Decorations, Entity, PathPromptOptions, Render, SharedString, Window,
    component::{
        Sizable, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        command::{Command, CommandItem, CommandState},
        list::ListItem,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        status_bar::StatusBar,
        table::{Column, DataTable, TableDelegate, TableState},
        toolbar::Toolbar,
        tree::{TreeItem, TreeState, tree},
    },
    div,
    prelude::*,
    px,
};
use rshp::{
    CrsInfo, Feature, GroupId, LayerId, LayerTree, LayerTreeNode, LoadOptions, MapError, MapView,
    VectorDataset,
};

use crate::{
    crs::{CrsDatabase, CrsEntry},
    symbology::SymbologyEditor,
    theme::*,
};

const ATTRIBUTE_PAGE_SIZE: usize = 10;
const MAX_RECENT_FILES: usize = 8;

struct AttributeTable {
    fields: Vec<String>,
    features: Vec<Feature>,
    columns: Vec<Column>,
}

impl AttributeTable {
    fn new(fields: Vec<String>, features: Vec<Feature>) -> Self {
        let columns = std::iter::once(Column::new("fid", "FID").width(96.))
            .chain(
                fields
                    .iter()
                    .map(|field| Column::new(field.clone(), field.clone()).width(192.)),
            )
            .collect();
        Self {
            fields,
            features,
            columns,
        }
    }

    fn set_data(&mut self, fields: Vec<String>, features: Vec<Feature>) {
        *self = Self::new(fields, features);
    }
}

impl TableDelegate for AttributeTable {
    fn columns_count(&self, _: &gpui_kit::App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &gpui_kit::App) -> usize {
        self.features.len()
    }

    fn column(&self, col_ix: usize, _: &gpui_kit::App) -> Column {
        self.columns[col_ix].clone()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let feature = &self.features[row_ix];
        let (field, text) = if col_ix == 0 {
            (
                "fid".into(),
                feature.id.unwrap_or(row_ix as u64).to_string(),
            )
        } else {
            let field = self.fields[col_ix - 1].clone();
            let text = feature
                .attributes
                .get(col_ix - 1)
                .map(|attribute| attribute.value.to_string())
                .unwrap_or_default();
            (field, text)
        };
        let row_id = feature.id.unwrap_or(row_ix as u64);
        div()
            .debug_selector(|| format!("attribute-cell-{row_id}-{field}"))
            .child(text)
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &gpui_kit::App) -> Option<SharedString> {
        let feature = self.features.get(row_ix)?;
        if col_ix == 0 {
            return Some(feature.id.unwrap_or(row_ix as u64).to_string().into());
        }
        feature
            .attributes
            .get(col_ix - 1)
            .map(|attribute| attribute.value.to_string().into())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AppMenu {
    File,
    View,
    Help,
}

pub struct RshperApp {
    pub(crate) map: Entity<MapView>,
    layer_tree_state: Entity<TreeState>,
    recent_files: Vec<PathBuf>,
    recent_files_path: Option<PathBuf>,
    about_open: bool,
    crs: Option<CrsInfo>,
    crs_database: CrsDatabase,
    crs_picker_open: bool,
    crs_query: String,
    crs_command: Option<Entity<CommandState>>,
    pub(crate) selected_layer: Option<LayerId>,
    attributes_open: bool,
    attribute_page: usize,
    attribute_table: Option<Entity<TableState<AttributeTable>>>,
    attribute_table_layer: Option<LayerId>,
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
        #[cfg(test)]
        gpui_kit::init(cx);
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
            layer_tree_state: cx.new(|cx| TreeState::new(cx).items(Vec::new())),
            recent_files,
            recent_files_path,
            about_open: false,
            crs: None,
            crs_database,
            crs_picker_open: false,
            crs_query: String::new(),
            crs_command: None,
            selected_layer: None,
            attributes_open: false,
            attribute_page: 0,
            attribute_table: None,
            attribute_table_layer: None,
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

    fn open_crs_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.crs_picker_open = true;
        self.crs_query.clear();
        let this = cx.entity();
        let state = self
            .crs_command
            .get_or_insert_with(|| cx.new(|cx| CommandState::new(window, cx)))
            .clone();
        state.update(cx, |state, cx| state.set_query("", window, cx));
        let focus_state = state.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let state = state.clone();
            let this = this.clone();
            dialog
                .close_button(false)
                .p_0()
                .content(move |content, _, cx| {
                    let query = this.read(cx).crs_query.clone();
                    let entries = this
                        .read(cx)
                        .crs_database
                        .search(&query)
                        .cloned()
                        .collect::<Vec<_>>();
                    content.child(
                        Command::new(&state)
                            .placeholder("Type a CRS code, name, area, or projection")
                            .items(entries.into_iter().map(|entry| {
                                CommandItem::new()
                                    .label(format!(
                                        "{} | {}{}",
                                        entry.info.label,
                                        entry.name,
                                        if entry.deprecated {
                                            " (deprecated)"
                                        } else {
                                            ""
                                        },
                                    ))
                                    .keywords([
                                        entry.info.label.clone(),
                                        entry.name.clone(),
                                        entry.area.clone().unwrap_or_default(),
                                        entry.projection.clone().unwrap_or_default(),
                                    ])
                            }))
                            .on_query({
                                let this = this.clone();
                                move |query, _, cx| {
                                    this.update(cx, |this, _| {
                                        this.crs_query = query.to_string();
                                    });
                                }
                            })
                            .on_confirm({
                                let this = this.clone();
                                let entries = this
                                    .read(cx)
                                    .crs_database
                                    .search(&this.read(cx).crs_query.clone())
                                    .cloned()
                                    .collect::<Vec<_>>();
                                move |index, window, cx| {
                                    if let Some(entry) = entries.get(index.row).cloned() {
                                        this.update(cx, |this, cx| this.select_crs(entry, cx));
                                    }
                                    window.close_dialog(cx);
                                }
                            })
                            .on_cancel({
                                let this = this.clone();
                                move |_, cx| {
                                    this.update(cx, |this, _| {
                                        this.crs_picker_open = false;
                                    });
                                }
                            }),
                    )
                })
        });
        focus_state.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = true;
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            let close_this = this.clone();
            dialog
                .title("rshper")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .child("A fast vector data viewer built with Rust and GPUI.")
                        .child("GDAL / GEOS / PROJ / rshp")
                        .child("https://github.com/HPDell/rshp"),
                )
                .footer(
                    div()
                        .child(
                            Button::new("about-close")
                                .label("Close")
                                .debug_selector(|| "about-close".into())
                                .on_click(move |_, window, cx| {
                                    close_this.update(cx, |this, _| {
                                        this.about_open = false;
                                    });
                                    window.close_dialog(cx);
                                }),
                        )
                        .into_any_element(),
                )
                .on_close(move |_, _, cx| {
                    this.update(cx, |this, _| {
                        this.about_open = false;
                    });
                })
        });
        cx.notify();
    }

    fn select_crs(&mut self, entry: CrsEntry, cx: &mut Context<Self>) {
        if self.set_crs(&entry.info.definition, &entry.info.label, cx) {
            self.crs_picker_open = false;
        }
        cx.notify();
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
            .map(|node| self.tree_item(node, cx))
            .collect::<Vec<_>>();
        self.layer_tree_state.update(cx, |state, cx| {
            state.set_items(nodes, cx);
        });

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
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child("Layers"),
                    )
                    .child(
                        Button::new("layers-close")
                            .ghost()
                            .xsmall()
                            .label("Hide")
                            .debug_selector(|| "layers-close".into())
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
                    .child(tree(&self.layer_tree_state, {
                        let selected_layer = self.selected_layer;
                        let this = cx.entity();
                        move |ix, entry, _, _, _| {
                            let item = entry.item();
                            let id = item
                                .id
                                .rsplit_once('-')
                                .and_then(|(_, id)| id.parse::<u64>().ok())
                                .map(LayerId)
                                .unwrap_or(LayerId(0));
                            let is_group = entry.is_folder();
                            let selector = if is_group {
                                format!("group-toggle-{}", id.0)
                            } else {
                                format!("layer-select-{}", id.0)
                            };
                            let checkbox_selector = if is_group {
                                format!("group-visible-{}", id.0)
                            } else {
                                format!("layer-{}", id.0)
                            };
                            let selected = !is_group && selected_layer == Some(id);
                            let group_id = GroupId(id.0);
                            let visible = !entry.is_disabled();
                            ListItem::new(ix)
                                .selected(selected)
                                .pl(px(8.0 + entry.depth() as f32 * 16.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Checkbox::new(checkbox_selector.clone())
                                                .debug_selector(|| checkbox_selector)
                                                .checked(visible)
                                                .on_change({
                                                    let this = this.clone();
                                                    move |_, _, app| {
                                                        this.update(app, |this, cx| {
                                                            if is_group {
                                                                this.toggle_group_visible(
                                                                    group_id, !visible, cx,
                                                                );
                                                            } else {
                                                                this.toggle_layer(id, !visible, cx);
                                                            }
                                                        });
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new(SharedString::from(selector.clone()))
                                                .ghost()
                                                .xsmall()
                                                .debug_selector(|| selector.to_string())
                                                .label(if is_group {
                                                    format!(
                                                        "{} {}",
                                                        if entry.is_expanded() { "-" } else { "+" },
                                                        item.label
                                                    )
                                                } else {
                                                    item.label.to_string()
                                                })
                                                .on_click({
                                                    let this = this.clone();
                                                    move |_, _, app| {
                                                        this.update(app, |this, cx| {
                                                            if is_group {
                                                                this.toggle_group_collapsed(
                                                                    group_id, cx,
                                                                );
                                                            } else {
                                                                this.select_layer(id, cx);
                                                            }
                                                        });
                                                    }
                                                }),
                                        ),
                                )
                        }
                    })),
            )
    }

    fn tree_item(&self, node: LayerTreeNode, cx: &Context<Self>) -> TreeItem {
        match node {
            LayerTreeNode::Group(id) => {
                let group = self.map.read(cx).tree().group(id).unwrap();
                let collapsed = self.collapsed_groups.contains(&id);
                TreeItem::new(format!("group-{}", id.0), group.name.clone())
                    .disabled(!group.visible)
                    .expanded(!collapsed)
                    .children(
                        group
                            .children()
                            .iter()
                            .map(|child| self.tree_item(*child, cx)),
                    )
            }
            LayerTreeNode::Layer(id) => {
                let (name, visible) = self
                    .map
                    .read(cx)
                    .tree()
                    .layer_node(id)
                    .map(|node| (node.data.name.clone(), node.visible))
                    .unwrap_or_default();
                TreeItem::new(format!("layer-{}", id.0), name).disabled(!visible)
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

    fn render_attributes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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

        if self.attribute_table_layer != self.selected_layer {
            self.attribute_table_layer = self.selected_layer;
            self.attribute_table = Some(cx.new(|cx| {
                TableState::new(
                    AttributeTable::new(fields.clone(), features.clone()),
                    window,
                    cx,
                )
            }));
        } else if let Some(table) = &self.attribute_table {
            table.update(cx, |table, cx| {
                table
                    .delegate_mut()
                    .set_data(fields.clone(), features.clone());
                cx.notify();
            });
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
                        Button::new("attributes-close")
                            .ghost()
                            .xsmall()
                            .label("Hide")
                            .debug_selector(|| "attributes-close".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attributes_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().id("attributes-table").flex_1().min_h_0().child(
                    self.attribute_table
                        .as_ref()
                        .map(|state| {
                            DataTable::new(state)
                                .small()
                                .bordered(true)
                                .stripe(true)
                                .into_any_element()
                        })
                        .unwrap_or_else(|| div().child("No layer selected").into_any_element()),
                ),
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
                        Button::new("attributes-previous")
                            .ghost()
                            .xsmall()
                            .label("Previous")
                            .debug_selector(|| "attributes-previous".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attribute_page = this.attribute_page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("Page {} / {}", page + 1, page_count))
                    .child(
                        Button::new("attributes-next")
                            .ghost()
                            .xsmall()
                            .label("Next")
                            .debug_selector(|| "attributes-next".into())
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
            Some(render_titlebar())
        } else {
            None
        };
        let symbology_editor = if self.symbology_editor.open {
            Some(self.render_symbology_editor(window, cx))
        } else {
            None
        };
        let attributes = if self.attributes_open {
            Some(self.render_attributes(window, cx))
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
                StatusBar::new()
                    .w_full()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(BORDER)
                    .bg(TOOLBAR)
                    .left(status)
                    .right(
                        Button::new("status-crs")
                            .ghost()
                            .xsmall()
                            .label(crs_status)
                            .debug_selector(|| "status-crs".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_crs_picker(window, cx);
                            })),
                    ),
            )
    }
}

impl RshperApp {
    fn render_menu_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        Toolbar::new("menu-bar")
            .xsmall()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(BORDER)
            .bg(TOOLBAR)
            .content(self.top_menu_button(AppMenu::File, cx))
            .content(self.top_menu_button(AppMenu::View, cx))
            .content(self.top_menu_button(AppMenu::Help, cx))
            .into_any_element()
    }

    fn top_menu_button(&mut self, menu: AppMenu, cx: &mut Context<Self>) -> AnyElement {
        let label = match menu {
            AppMenu::File => "File",
            AppMenu::View => "View",
            AppMenu::Help => "Help",
        };
        let this = cx.entity();
        let button = Button::new(SharedString::from(format!("menu-{label}")))
            .ghost()
            .xsmall()
            .label(label)
            .debug_selector(|| format!("menu-{label}"));
        match menu {
            AppMenu::File => {
                let recent_files = self.recent_files.clone();
                button
                    .dropdown_menu(move |menu, window, cx| {
                        menu.item(menu_item(
                            this.clone(),
                            "Open",
                            "file-open",
                            |this, _, cx| {
                                this.prompt_open(cx);
                            },
                        ))
                        .item(PopupMenuItem::submenu(
                            "Open Recent",
                            recent_menu(this.clone(), recent_files.clone(), false, window, cx),
                        ))
                        .separator()
                        .item(menu_item(this.clone(), "Add", "file-add", |this, _, cx| {
                            this.prompt_add_layer(cx);
                        }))
                        .item(PopupMenuItem::submenu(
                            "Add Recent",
                            recent_menu(this.clone(), recent_files.clone(), true, window, cx),
                        ))
                        .separator()
                        .item(menu_item(
                            this.clone(),
                            "Quit",
                            "file-quit",
                            |_, _, cx| {
                                cx.quit();
                            },
                        ))
                    })
                    .into_any_element()
            }
            AppMenu::View => button
                .dropdown_menu(move |menu, _, _| {
                    menu.item(menu_item(
                        this.clone(),
                        "Layers",
                        "menu-Layers",
                        |this, _, cx| {
                            this.toggle_layers_panel(cx);
                        },
                    ))
                    .item(menu_item(
                        this.clone(),
                        "Attributes",
                        "menu-Attributes",
                        |this, _, cx| {
                            this.toggle_attributes(cx);
                        },
                    ))
                    .item(menu_item(
                        this.clone(),
                        "Symbology",
                        "menu-Symbology",
                        |this, _, cx| {
                            this.toggle_symbology_editor(cx);
                        },
                    ))
                    .separator()
                    .item(menu_item(
                        this.clone(),
                        "CRS",
                        "menu-CRS",
                        |this, window, cx| this.open_crs_picker(window, cx),
                    ))
                })
                .into_any_element(),
            AppMenu::Help => button
                .dropdown_menu(move |menu, _, _| {
                    menu.item(menu_item(
                        this.clone(),
                        "About",
                        "help-about",
                        |this, window, cx| this.open_about(window, cx),
                    ))
                })
                .into_any_element(),
        }
    }
}

fn menu_item(
    this: Entity<RshperApp>,
    label: &'static str,
    selector: &'static str,
    on_click: impl Fn(&mut RshperApp, &mut Window, &mut Context<RshperApp>) + Clone + 'static,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        let this = this.clone();
        let on_click = on_click.clone();
        div()
            .id(selector)
            .debug_selector(|| selector.into())
            .px_2()
            .py_0()
            .text_xs()
            .hover(|style| style.bg(HOVER))
            .child(label)
            .on_click(move |_, window, cx| {
                this.update(cx, |this, cx| on_click(this, window, cx));
            })
    })
}

fn recent_menu(
    this: Entity<RshperApp>,
    files: Vec<PathBuf>,
    add: bool,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Entity<PopupMenu> {
    PopupMenu::build(window, cx, |menu, _, _| {
        let menu = if files.is_empty() {
            menu.item(PopupMenuItem::label("No recent files"))
        } else {
            menu
        };
        let prefix = if add { "add-recent" } else { "recent" };
        files.into_iter().fold(menu, |menu, path| {
            let label = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let selector = SharedString::from(format!("{prefix}-{}", path.display()));
            menu.item(PopupMenuItem::element({
                let this = this.clone();
                move |_, _| {
                    let this = this.clone();
                    div()
                        .id(selector.clone())
                        .debug_selector(|| selector.to_string())
                        .px_2()
                        .pl_6()
                        .text_xs()
                        .child(label.clone())
                        .child(
                            div()
                                .text_xs()
                                .text_color(MUTED)
                                .child(path.display().to_string()),
                        )
                        .on_click({
                            let path = path.clone();
                            move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    if add {
                                        this.add_layer_async(path.clone(), cx);
                                    } else {
                                        this.open_async(path.clone(), cx);
                                    }
                                });
                            }
                        })
                }
            }))
        })
    })
}

fn render_titlebar() -> impl IntoElement + use<> {
    TitleBar::new()
        .h_8()
        .w_full()
        .flex_shrink_0()
        .border_b_1()
        .border_color(BORDER)
        .bg(PANEL)
        .child(
            div()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child("rshper"),
        )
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
    use gpui_kit::TestAppContext;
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

    #[gpui_kit::test]
    fn layer_and_crs_controls(cx: &mut TestAppContext) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = app.insert(
                cx.new(|cx| {
                    let mut app = RshperApp::with_recent_files_path(cx, None);
                    app.open_and_report(path, cx);
                    app
                })
                .clone(),
            );
            gpui_kit::base::Root::new(app.clone(), window, cx)
        });
        let view = app.unwrap();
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

        cx.simulate_keystrokes("3 8 5 7");
        assert_eq!(cx.read(|cx| view.read(cx).crs_query.clone()), "3857");
        cx.simulate_keystrokes("enter");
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

    #[gpui_kit::test]
    fn attribute_table_controls(cx: &mut TestAppContext) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = app.insert(
                cx.new(|cx| {
                    let mut app = RshperApp::with_recent_files_path(cx, None);
                    app.open_and_report(path, cx);
                    app
                })
                .clone(),
            );
            gpui_kit::base::Root::new(app.clone(), window, cx)
        });
        let view = app.unwrap();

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

    #[gpui_kit::test]
    fn symbology_controls(cx: &mut TestAppContext) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = app.insert(
                cx.new(|cx| {
                    let mut app = RshperApp::with_recent_files_path(cx, None);
                    app.open_and_report(path, cx);
                    app
                })
                .clone(),
            );
            gpui_kit::base::Root::new(app.clone(), window, cx)
        });
        let view = app.unwrap();

        let view_menu = cx.debug_bounds("menu-View").expect("View menu");
        cx.simulate_click(view_menu.center(), Default::default());
        let menu = cx.debug_bounds("menu-Symbology").expect("symbology menu");
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).symbology_editor.open));
        assert!(cx.debug_bounds("Fill-attribute-select").is_none());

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
        assert!(cx.debug_bounds("Fill-attribute-name").is_none());
        assert!(cx.debug_bounds("Fill-attribute-code").is_some());
        let attribute = cx
            .debug_bounds("Fill-attribute-select")
            .expect("Fill attribute dropdown");
        cx.simulate_click(attribute.center(), Default::default());
        let state = cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .attribute_selects
                .get(&crate::symbology::SymbologyTab::Fill)
                .unwrap()
                .clone()
        });
        state.update(cx, |_, cx| {
            cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some(
                "code".into(),
            )));
        });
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

        let fill = cx.debug_bounds("section-Fill").expect("Fill tab");
        cx.simulate_click(fill.center(), Default::default());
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
        let attribute_state = cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .attribute_selects
                .get(&crate::symbology::SymbologyTab::Size)
                .unwrap()
                .clone()
        });
        attribute_state.update(cx, |_, cx| {
            cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some(
                "score".into(),
            )));
        });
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
        assert!(cx.read(|cx| {
            let methods = &view.read(cx).symbology_editor.methods;
            methods.get(&crate::symbology::SymbologyTab::Fill)
                == Some(&rshp::symbology::MappingMethod::Continuous)
                && methods.get(&crate::symbology::SymbologyTab::Size)
                    == Some(&rshp::symbology::MappingMethod::Classified)
        }));

        let size = cx.debug_bounds("section-Size").expect("size tab");
        cx.simulate_click(size.center(), Default::default());
        let shape_tab = cx.debug_bounds("section-Shape/Lty").expect("shape tab");
        cx.simulate_click(shape_tab.center(), Default::default());
        assert!(cx.debug_bounds("Shape/Lty-mapping-Continuous").is_none());
        assert!(cx.debug_bounds("Shape/Lty-mapping-Classified").is_none());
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

    #[gpui_kit::test]
    fn mapping_editors_update_scales(cx: &mut TestAppContext) {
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

        let classified = cx
            .debug_bounds("Fill-mapping-Classified")
            .expect("classified mapping");
        cx.simulate_click(classified.center(), Default::default());
        assert!(cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .methods
                .get(&crate::symbology::SymbologyTab::Fill)
                == Some(&rshp::symbology::MappingMethod::Classified)
        }));
        let plus = cx.debug_bounds("Fill-classes-plus").expect("add class");
        cx.simulate_click(plus.center(), Default::default());
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            match &style.points.fill {
                SymbolValue::Mapped(Scale::Classified { breaks, values, .. }) => {
                    breaks.len() == 5 && values.len() == 4
                }
                _ => false,
            }
        }));

        let fill = cx.debug_bounds("section-Fill").expect("Fill section");
        cx.simulate_click(fill.center(), Default::default());
        let size = cx.debug_bounds("section-Size").expect("size section");
        cx.simulate_click(size.center(), Default::default());
        let discrete = cx
            .debug_bounds("Size-mapping-Discrete")
            .expect("discrete mapping");
        cx.simulate_click(discrete.center(), Default::default());
        let attribute = cx
            .debug_bounds("Size-attribute-select")
            .expect("Size attribute dropdown");
        cx.simulate_click(attribute.center(), Default::default());
        let state = cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .attribute_selects
                .get(&crate::symbology::SymbologyTab::Size)
                .unwrap()
                .clone()
        });
        state.update(cx, |_, cx| {
            cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some(
                "code".into(),
            )));
        });
        assert!(cx.read(|cx| {
            view.read(cx)
                .symbology_editor
                .attributes
                .get(&crate::symbology::SymbologyTab::Size)
                .map(String::as_str)
                == Some("code")
        }));
        assert!(cx.debug_bounds("Size-value-2").is_some());
        view.update(cx, |app, cx| {
            app.cycle_discrete_value(crate::symbology::SymbologyTab::Size, "2".into(), cx);
        });
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            match &style.points.size {
                SymbolValue::Mapped(Scale::Discrete { values, .. }) => {
                    values.get("2") == Some(&32.0)
                }
                _ => false,
            }
        }));

        view.update(cx, |app, cx| {
            app.symbology_editor.tab = crate::symbology::SymbologyTab::Fill;
            app.symbology_editor.methods.insert(
                crate::symbology::SymbologyTab::Fill,
                rshp::symbology::MappingMethod::Continuous,
            );
            app.apply_symbology_mapping(cx);
            app.update_continuous_curve(
                crate::symbology::SymbologyTab::Fill,
                vec![(0.0, 0.0), (0.5, 0.9), (1.0, 1.0)],
                cx,
            );
        });
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            match &style.points.fill {
                SymbolValue::Mapped(Scale::Continuous { curve, .. }) => {
                    curve.get(1) == Some(&(0.5, 0.9))
                }
                _ => false,
            }
        }));
        view.update(cx, |app, cx| {
            app.set_ramp_color(
                crate::symbology::SymbologyTab::Fill,
                false,
                crate::symbology::PALETTE[2],
                cx,
            );
        });
        assert!(cx.read(|cx| {
            let style = view
                .read(cx)
                .map
                .read(cx)
                .layer_symbology(LayerId(1))
                .unwrap();
            match &style.points.fill {
                SymbolValue::Mapped(Scale::Continuous { range, .. }) => {
                    range[1] == crate::symbology::PALETTE[2]
                }
                _ => false,
            }
        }));
    }

    #[gpui_kit::test]
    fn recent_files_menu_reopens_a_file(cx: &mut TestAppContext) {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../rshp/examples/data/demo.geojson");
        let attributes = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = app.insert(
                cx.new(|cx| {
                    let mut app = RshperApp::with_recent_files_path(cx, None);
                    app.open_and_report(&attributes, cx);
                    app.open_and_report(&demo, cx);
                    app
                })
                .clone(),
            );
            gpui_kit::base::Root::new(app.clone(), window, cx)
        });
        let view = app.unwrap();

        let file_menu = cx.debug_bounds("menu-File").expect("File menu");
        cx.simulate_click(file_menu.center(), Default::default());
        assert!(cx.debug_bounds("file-open").is_some());
        assert!(cx.debug_bounds("file-add").is_some());
        assert!(cx.debug_bounds("file-quit").is_some());
        cx.simulate_keystrokes("escape");
        view.update(cx, |app, cx| app.open_async(attributes.clone(), cx));
        cx.run_until_parked();

        assert_eq!(
            cx.read(|cx| view.read(cx).current_file.clone()),
            Some(attributes.clone())
        );
        assert_eq!(
            cx.read(|cx| view.read(cx).recent_files[0].clone()),
            attributes
        );
        assert!(cx.read(|cx| view.read(cx).error.is_none()));
        assert_eq!(
            cx.read(|cx| view.read(cx).map.read(cx).tree().layers().count()),
            1
        );
    }

    #[gpui_kit::test]
    fn about_dialog_and_outside_click_close_menus(cx: &mut TestAppContext) {
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = app.insert(
                cx.new(|cx| RshperApp::with_recent_files_path(cx, None))
                    .clone(),
            );
            gpui_kit::base::Root::new(app.clone(), window, cx)
        });
        let view = app.unwrap();

        let file_menu = cx.debug_bounds("menu-File").expect("File menu");
        cx.simulate_click(file_menu.center(), Default::default());
        assert!(cx.debug_bounds("file-open").is_some());
        cx.simulate_click(gpui_kit::point(px(650.0), px(400.0)), Default::default());
        assert!(cx.debug_bounds("file-open").is_none());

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

    #[gpui_kit::test]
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

    #[gpui_kit::test]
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
        assert!(cx.debug_bounds("file-add").is_some());
        cx.simulate_keystrokes("escape");
        view.update(cx, |app, cx| app.add_layer_async(demo.clone(), cx));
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

    #[gpui_kit::test]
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

    #[gpui_kit::test]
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

    #[gpui_kit::test]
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
