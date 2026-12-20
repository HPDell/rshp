use std::path::{Path, PathBuf};

use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, PathPromptOptions, Render, SharedString, Window,
    div, prelude::*, rgb,
};
use rshp::{CrsInfo, LayerId, LayerTree, LoadOptions, MapError, MapView, VectorDataset};

use crate::crs::{CrsDatabase, CrsEntry};

const CRS_PAGE_SIZE: usize = 8;
const ATTRIBUTE_PAGE_SIZE: usize = 10;

pub struct RshperApp {
    map: Entity<MapView>,
    crs: Option<CrsInfo>,
    crs_database: CrsDatabase,
    crs_picker_open: bool,
    crs_query: String,
    crs_page: usize,
    crs_focus: FocusHandle,
    selected_layer: Option<LayerId>,
    attributes_open: bool,
    attribute_page: usize,
    current_file: Option<PathBuf>,
    error: Option<String>,
}

impl RshperApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (crs_database, error) = match CrsDatabase::load() {
            Ok(database) => (database, None),
            Err(error) => (CrsDatabase::default(), Some(error.to_string())),
        };
        Self {
            map: cx.new(|_| MapView::from_tree(LayerTree::new("No file"))),
            crs: None,
            crs_database,
            crs_picker_open: false,
            crs_query: String::new(),
            crs_page: 0,
            crs_focus: cx.focus_handle(),
            selected_layer: None,
            attributes_open: false,
            attribute_page: 0,
            current_file: None,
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
        let target = target_for_open(self.crs.as_ref(), path)?;
        let dataset = VectorDataset::open_with_options(
            path,
            LoadOptions {
                target_crs: target.definition.clone(),
                ..LoadOptions::default()
            },
        )?;
        let first_source = dataset.layers[0].source_crs.clone();
        let tree = tree_from_dataset(dataset);
        self.selected_layer = tree.layers().next().map(|node| node.id);
        self.attribute_page = 0;
        self.map.update(cx, |map, cx| map.set_tree(tree, cx));
        if self.crs.is_none() {
            self.crs = Some(first_source);
        } else {
            self.crs = Some(target);
        }
        self.current_file = Some(path.to_path_buf());
        self.error = None;
        Ok(())
    }

    fn prompt_open(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open vector data".into()),
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    this.update(cx, |this, cx| this.open_and_report(path, cx))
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
                    .py_1()
                    .rounded_md()
                    .hover(|style| style.bg(rgb(0xe2e8f0)))
                    .child(title)
                    .child(div().text_xs().text_color(rgb(0x64748b)).child(subtitle))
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
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(rgb(0x94a3b8))
            .bg(rgb(0xf8fafc))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "crs-search".into())
                            .flex_1()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(0x3b82f6))
                            .bg(rgb(0xffffff))
                            .text_color(if self.crs_query.is_empty() {
                                rgb(0x94a3b8)
                            } else {
                                rgb(0x172033)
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
                            .py_1()
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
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
                            .py_1()
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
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
                            .py_1()
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
                            .child("Next")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.crs_page = (this.crs_page + 1).min(page_count - 1);
                                cx.notify();
                            })),
                    ),
            )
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
        let selected = self
            .selected_layer
            .and_then(|id| self.map.read(cx).tree().layer(id).cloned());
        let layer_name = selected
            .as_ref()
            .map(|layer| layer.name.clone())
            .unwrap_or_else(|| "No layer selected".into());
        let fields = selected
            .as_ref()
            .and_then(|layer| layer.features.first())
            .map(|feature| {
                feature
                    .attributes
                    .iter()
                    .map(|attribute| attribute.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let total = selected
            .as_ref()
            .map(|layer| layer.features.len())
            .unwrap_or(0);
        let page_count = total.div_ceil(ATTRIBUTE_PAGE_SIZE).max(1);
        self.attribute_page = self.attribute_page.min(page_count - 1);
        let page = self.attribute_page;
        let features = selected
            .as_ref()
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
                    .py_1()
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
                        .py_1()
                        .child(attribute.value.to_string()),
                );
            }
            rows.push(
                div()
                    .debug_selector(|| format!("attribute-row-{row_id}"))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(0xe2e8f0))
                    .child(
                        div()
                            .w_24()
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .child(row_id.to_string()),
                    )
                    .children(cells),
            );
        }

        div()
            .h_72()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(0x94a3b8))
            .bg(rgb(0xffffff))
            .child(
                div()
                    .h_10()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(0xe2e8f0))
                    .child(format!("Attributes | {layer_name} | {total} features"))
                    .child(
                        div()
                            .id("attributes-close")
                            .debug_selector(|| "attributes-close".into())
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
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
                    .overflow_x_scroll()
                    .child(
                        div()
                            .min_w_full()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(rgb(0xcbd5e1))
                            .bg(rgb(0xf8fafc))
                            .child(
                                div()
                                    .w_24()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_1()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("FID"),
                            )
                            .children(header_cells),
                    )
                    .children(rows),
            )
            .child(
                div()
                    .h_8()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .child(
                        div()
                            .id("attributes-previous")
                            .debug_selector(|| "attributes-previous".into())
                            .px_2()
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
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
                            .rounded_md()
                            .hover(|style| style.bg(rgb(0xe2e8f0)))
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
        let layers = self
            .map
            .read(cx)
            .tree()
            .layers()
            .map(|node| (node.id, node.data.name.clone(), node.visible))
            .collect::<Vec<_>>();
        let crs_label = self
            .crs
            .as_ref()
            .map(|crs| crs.label.clone())
            .unwrap_or_else(|| "Not set".into());
        let status = self.error.clone().unwrap_or_else(|| {
            self.current_file
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "Open a vector file to begin".into())
        });
        if self.crs_picker_open {
            self.crs_focus.focus(window);
        }
        let crs_picker = if self.crs_picker_open {
            Some(self.render_crs_picker(cx))
        } else {
            None
        };
        let attributes = if self.attributes_open {
            Some(self.render_attributes(cx))
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0xf1f5f9))
            .text_color(rgb(0x172033))
            .child(
                div()
                    .h_10()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(0xcbd5e1))
                    .bg(rgb(0xffffff))
                    .child(menu_button("Open", cx, |this, cx| this.prompt_open(cx)))
                    .child(menu_button("Quit", cx, |_, cx| cx.quit()))
                    .child(menu_button("Attributes", cx, |this, cx| {
                        this.toggle_attributes(cx)
                    }))
                    .child(menu_button("CRS", cx, |this, cx| this.open_crs_picker(cx)))
                    .child(
                        div()
                            .pl_2()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(crs_label),
                    ),
            )
            .children(crs_picker)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w_64()
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(rgb(0xcbd5e1))
                            .bg(rgb(0xffffff))
                            .child(
                                div()
                                    .h_10()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .px_3()
                                    .border_b_1()
                                    .border_color(rgb(0xe2e8f0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Layers"),
                            )
                            .child(div().flex().flex_col().p_2().gap_1().children(
                                layers.into_iter().map(|(id, name, visible)| {
                                    let selected = self.selected_layer == Some(id);
                                    div()
                                        .id(("layer", id.0))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(if selected {
                                            rgb(0xdbeafe)
                                        } else {
                                            rgb(0xffffff)
                                        })
                                        .child(
                                            div()
                                                .id(("visibility", id.0))
                                                .debug_selector(|| format!("layer-{}", id.0))
                                                .child(if visible { "[x]" } else { "[ ]" })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.toggle_layer(id, !visible, cx);
                                                })),
                                        )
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
                                }),
                            )),
                    )
                    .child(div().flex_1().min_w_0().child(self.map.clone())),
            )
            .children(attributes)
            .child(
                div()
                    .h_6()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_3()
                    .text_xs()
                    .text_color(rgb(0x64748b))
                    .border_t_1()
                    .border_color(rgb(0xcbd5e1))
                    .bg(rgb(0xffffff))
                    .child(status),
            )
    }
}

fn menu_button<F>(
    label: &'static str,
    cx: &mut Context<RshperApp>,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&mut RshperApp, &mut Context<RshperApp>) + 'static,
{
    div()
        .id(SharedString::from(format!("menu-{label}")))
        .debug_selector(|| format!("menu-{label}"))
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .hover(|style| style.bg(rgb(0xe2e8f0)))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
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
            let mut app = RshperApp::new(cx);
            app.open_and_report(path, cx);
            app
        });
        assert_eq!(
            cx.read(|cx| view.read(cx).crs.as_ref().unwrap().label.clone()),
            "EPSG:4326"
        );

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

        let menu = cx.debug_bounds("menu-CRS").expect("CRS menu");
        cx.simulate_click(menu.center(), Default::default());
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
    }

    #[gpui::test]
    fn attribute_table_controls(cx: &mut TestAppContext) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rshp/examples/data/attributes.geojson");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut app = RshperApp::new(cx);
            app.open_and_report(path, cx);
            app
        });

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
        cx.simulate_click(menu.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).attributes_open));

        let layer = cx.debug_bounds("layer-select-1").expect("select layer");
        cx.simulate_click(layer.center(), Default::default());
        assert!(cx.read(|cx| view.read(cx).attributes_open));
        assert_eq!(cx.read(|cx| view.read(cx).selected_layer).unwrap().0, 1);
    }
}
