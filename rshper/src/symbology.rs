use std::collections::{BTreeMap, BTreeSet};

use gpui::{AnyElement, Context, PathPromptOptions, SharedString, Window, div, prelude::*};
use rshp::{
    AttributeValue, Feature, LayerId, VectorLayer,
    symbology::{
        Color, FillPattern, LayerSymbology, LineEnd, LineJoin, LineType, MappingMethod, PointShape,
        Scale, SymbolValue,
    },
};

use crate::{app::RshperApp, theme::*};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SymbologyTab {
    Fill,
    Color,
    Size,
    Shape,
    Alpha,
    Pattern,
}

impl SymbologyTab {
    pub const ALL: [Self; 6] = [
        Self::Fill,
        Self::Color,
        Self::Size,
        Self::Shape,
        Self::Alpha,
        Self::Pattern,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Color => "Color",
            Self::Size => "Size",
            Self::Shape => "Shape/Lty",
            Self::Alpha => "Alpha",
            Self::Pattern => "Pattern",
        }
    }
}

pub struct SymbologyEditor {
    pub open: bool,
    pub tab: SymbologyTab,
    pub method: MappingMethod,
    pub attributes: BTreeMap<SymbologyTab, String>,
    pub attribute_dropdown: Option<SymbologyTab>,
    pub enabled: BTreeSet<SymbologyTab>,
    pub collapsed: BTreeSet<SymbologyTab>,
}

impl Default for SymbologyEditor {
    fn default() -> Self {
        Self {
            open: false,
            tab: SymbologyTab::Fill,
            method: MappingMethod::Constant,
            attributes: BTreeMap::new(),
            attribute_dropdown: None,
            enabled: SymbologyTab::ALL.into_iter().collect(),
            collapsed: [
                SymbologyTab::Size,
                SymbologyTab::Shape,
                SymbologyTab::Alpha,
                SymbologyTab::Pattern,
            ]
            .into_iter()
            .collect(),
        }
    }
}

pub const PALETTE: [Color; 6] = [
    Color::new(0x25, 0x63, 0xeb),
    Color::new(0xdc, 0x26, 0x26),
    Color::new(0x05, 0x96, 0x69),
    Color::new(0x93, 0x33, 0xea),
    Color::new(0xd9, 0x77, 0x06),
    Color::new(0x08, 0x91, 0xb2),
];

impl RshperApp {
    pub(crate) fn toggle_symbology_editor(&mut self, cx: &mut Context<Self>) {
        self.symbology_editor.open = !self.symbology_editor.open;
        if self.symbology_editor.open
            && let Some(default_attribute) = self
                .selected_layer
                .and_then(|id| self.map.read(cx).tree().layer(id))
                .map(attributes)
                .and_then(|attributes| attributes.first().cloned())
        {
            for tab in SymbologyTab::ALL {
                self.symbology_editor
                    .attributes
                    .entry(tab)
                    .or_insert_with(|| default_attribute.clone());
            }
        }
        cx.notify();
    }

    pub(crate) fn render_symbology_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some((id, layer_name, fields)) = self.selected_layer.and_then(|id| {
            let layer = self.map.read(cx).tree().layer(id)?;
            Some((id, layer.name.clone(), attributes(layer)))
        }) else {
            return div()
                .p_2()
                .child("Select a layer to edit symbology")
                .into_any();
        };
        let enabled = self.symbology_editor.enabled.clone();
        let sections = SymbologyTab::ALL
            .into_iter()
            .filter(|tab| enabled.contains(tab))
            .map(|tab| self.render_symbology_section(id, &fields, tab, cx))
            .collect::<Vec<_>>();

        div()
            .id("symbology-panel")
            .w_80()
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(BORDER)
            .bg(PANEL)
            .child(
                div()
                    .h_8()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .border_b_1()
                    .border_color(BORDER_VARIANT)
                    .text_sm()
                    .child(format!("Symbology | {layer_name}"))
                    .child(
                        div()
                            .id("symbology-close")
                            .debug_selector(|| "symbology-close".into())
                            .text_xs()
                            .text_color(MUTED)
                            .child("Hide")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.symbology_editor.open = false;
                                this.symbology_editor.attribute_dropdown = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(BORDER_VARIANT)
                    .children(SymbologyTab::ALL.map(|tab| {
                        let checked = self.symbology_editor.enabled.contains(&tab);
                        parameter_checkbox(
                            tab,
                            checked,
                            cx.listener(move |this, _, _, cx| {
                                if checked {
                                    this.symbology_editor.enabled.remove(&tab);
                                    if this.symbology_editor.attribute_dropdown == Some(tab) {
                                        this.symbology_editor.attribute_dropdown = None;
                                    }
                                } else {
                                    this.symbology_editor.enabled.insert(tab);
                                }
                                cx.notify();
                            }),
                        )
                    })),
            )
            .child(
                div()
                    .id("symbology-sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(sections),
            )
            .into_any()
    }

    fn render_symbology_section(
        &mut self,
        id: LayerId,
        fields: &[String],
        tab: SymbologyTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapsed = self.symbology_editor.collapsed.contains(&tab);
        let content = if collapsed {
            None
        } else {
            Some(self.render_mapping_controls(id, fields, tab, cx))
        };
        div()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(BORDER_VARIANT)
            .child(
                div()
                    .id(SharedString::from(format!("section-{}", tab.label())))
                    .debug_selector(|| format!("section-{}", tab.label()))
                    .h_7()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .hover(|style| style.bg(HOVER))
                    .child(if collapsed { "+" } else { "-" })
                    .child(tab.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.symbology_editor.tab = tab;
                        if collapsed {
                            this.symbology_editor.collapsed.remove(&tab);
                        } else {
                            this.symbology_editor.collapsed.insert(tab);
                        }
                        cx.notify();
                    })),
            )
            .children(content)
            .into_any()
    }

    fn render_mapping_controls(
        &mut self,
        id: LayerId,
        fields: &[String],
        tab: SymbologyTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let attribute_is_valid = self
            .symbology_editor
            .attributes
            .get(&tab)
            .map(|attribute| fields.contains(attribute))
            .unwrap_or(false);
        if !attribute_is_valid {
            if let Some(default_attribute) = fields.first() {
                self.symbology_editor
                    .attributes
                    .insert(tab, default_attribute.clone());
            } else {
                self.symbology_editor.attributes.remove(&tab);
            }
        }
        let method = self.symbology_editor.method;
        let mapping = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .children(MappingMethod::ALL.map(|mapping| {
                editor_button(
                    mapping.label(),
                    &format!("{}-mapping-{}", tab.label(), mapping.label()),
                    mapping == method,
                    cx.listener(move |this, _, _, cx| {
                        this.symbology_editor.tab = tab;
                        this.symbology_editor.method = mapping;
                        this.apply_symbology_mapping(cx);
                    }),
                )
            }));
        let selected_attribute = self.symbology_editor.attributes.get(&tab).cloned();
        let dropdown_open = self.symbology_editor.attribute_dropdown == Some(tab);
        let options = dropdown_open.then(|| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .rounded_sm()
                .border_1()
                .border_color(BORDER)
                .bg(TOOLBAR)
                .children(fields.iter().cloned().map(|field| {
                    let selected = selected_attribute.as_deref() == Some(field.as_str());
                    let selector = format!("{}-attribute-{field}", tab.label());
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(|| selector)
                        .w_full()
                        .px_1()
                        .py_0()
                        .text_xs()
                        .bg(if selected { SELECTED } else { TOOLBAR })
                        .hover(|style| style.bg(HOVER))
                        .child(field.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.symbology_editor.tab = tab;
                            this.symbology_editor.attributes.insert(tab, field.clone());
                            this.symbology_editor.attribute_dropdown = None;
                            this.apply_symbology_mapping(cx);
                        }))
                }))
                .into_any()
        });
        let attributes = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(section_label("Attribute"))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "{}-attribute-select",
                                tab.label()
                            )))
                            .debug_selector(|| format!("{}-attribute-select", tab.label()))
                            .flex_1()
                            .min_w_0()
                            .h_6()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(BORDER)
                            .bg(TOOLBAR)
                            .text_xs()
                            .hover(|style| style.bg(HOVER))
                            .child(selected_attribute.unwrap_or_else(|| "None".into()))
                            .child(if dropdown_open { "▴" } else { "▾" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.symbology_editor.tab = tab;
                                this.symbology_editor.attribute_dropdown =
                                    if dropdown_open { None } else { Some(tab) };
                                cx.notify();
                            })),
                    ),
            )
            .children(options);
        let controls = match tab {
            SymbologyTab::Fill | SymbologyTab::Color => self.render_color_controls(id, tab, cx),
            SymbologyTab::Size => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(number_row("Point size", NumberTarget::PointSize, cx))
                .child(number_row("Line lwd", NumberTarget::LineWidth, cx))
                .child(number_row("Polygon lwd", NumberTarget::PolygonWidth, cx))
                .into_any(),
            SymbologyTab::Shape => self.render_shape_controls(cx),
            SymbologyTab::Alpha => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(number_row("Fill alpha", NumberTarget::FillAlpha, cx))
                .child(number_row("Color alpha", NumberTarget::ColorAlpha, cx))
                .into_any(),
            SymbologyTab::Pattern => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(self.render_color_controls(id, tab, cx))
                .child(number_row("Pattern size", NumberTarget::PatternSize, cx))
                .child(number_row(
                    "Pattern density",
                    NumberTarget::PatternDensity,
                    cx,
                ))
                .into_any(),
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_1()
            .pb_2()
            .child(mapping)
            .child(attributes)
            .child(controls)
            .into_any()
    }

    fn render_color_controls(
        &mut self,
        _id: LayerId,
        tab: SymbologyTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(section_label("Palette"))
            .children(PALETTE.map(|color| {
                div()
                    .id(SharedString::from(format!("color-{}", color.hex())))
                    .debug_selector(|| format!("color-{}", color.hex()))
                    .w_6()
                    .h_6()
                    .rounded_sm()
                    .border_1()
                    .border_color(MUTED)
                    .bg(color.gpui(1.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_symbology(
                            |style| match tab {
                                SymbologyTab::Fill => {
                                    style.points.fill = SymbolValue::Constant(color);
                                    style.polygons.fill = SymbolValue::Constant(color);
                                }
                                SymbologyTab::Color => {
                                    style.points.col = SymbolValue::Constant(color);
                                    style.lines.col = SymbolValue::Constant(color);
                                    style.polygons.col = SymbolValue::Constant(color);
                                }
                                SymbologyTab::Pattern => {
                                    style.polygons.pattern_col = SymbolValue::Constant(color);
                                }
                                _ => {}
                            },
                            cx,
                        );
                    }))
            }))
            .into_any()
    }

    fn render_shape_controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let point_shapes = [
            PointShape::Circle,
            PointShape::Square,
            PointShape::Triangle,
            PointShape::Diamond,
            PointShape::Cross,
            PointShape::Plus,
            PointShape::Star,
        ];
        let line_types = [
            LineType::Solid,
            LineType::Dashed,
            LineType::Dotted,
            LineType::DotDash,
            LineType::LongDash,
            LineType::TwoDash,
        ];
        let patterns = [
            FillPattern::None,
            FillPattern::Hatch,
            FillPattern::CrossHatch,
            FillPattern::Dots,
        ];
        let mut groups = Vec::new();
        groups.push(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(section_label("Point shape"))
                .children(point_shapes.map(|shape| {
                    editor_button(
                        point_shape_name(&shape),
                        &format!("shape-{}", point_shape_name(&shape)),
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.update_symbology(
                                |style| style.points.shape = SymbolValue::Constant(shape.clone()),
                                cx,
                            );
                        }),
                    )
                }))
                .child(
                    div()
                        .id("custom-image")
                        .debug_selector(|| "custom-image".into())
                        .px_1()
                        .rounded_md()
                        .border_1()
                        .border_color(BORDER)
                        .child("Image...")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.prompt_symbol_image(cx);
                        })),
                )
                .into_any(),
        );
        groups.push(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(section_label("Line type"))
                .children(line_types.map(|line_type| {
                    editor_button(
                        line_type_name(line_type),
                        &format!("lty-{}", line_type_name(line_type)),
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.update_symbology(
                                |style| {
                                    style.lines.lty = SymbolValue::Constant(line_type);
                                    style.polygons.lty = SymbolValue::Constant(line_type);
                                },
                                cx,
                            );
                        }),
                    )
                }))
                .into_any(),
        );
        groups.push(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(section_label("Polygon pattern"))
                .children(patterns.map(|pattern| {
                    editor_button(
                        pattern_name(pattern),
                        &format!("pattern-{}", pattern_name(pattern)),
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.update_symbology(
                                |style| style.polygons.pattern = SymbolValue::Constant(pattern),
                                cx,
                            );
                        }),
                    )
                }))
                .into_any(),
        );
        groups.push(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(section_label("Line join"))
                .children(
                    [LineJoin::Round, LineJoin::Bevel, LineJoin::Miter].map(|join| {
                        editor_button(
                            line_join_name(join),
                            &format!("join-{}", line_join_name(join)),
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.update_symbology(
                                    |style| {
                                        style.lines.linejoin = join;
                                        style.polygons.linejoin = join;
                                    },
                                    cx,
                                );
                            }),
                        )
                    }),
                )
                .child(section_label("Line end"))
                .children([LineEnd::Round, LineEnd::Butt, LineEnd::Square].map(|end| {
                    editor_button(
                        line_end_name(end),
                        &format!("end-{}", line_end_name(end)),
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.update_symbology(
                                |style| {
                                    style.lines.lineend = end;
                                    style.polygons.lineend = end;
                                },
                                cx,
                            );
                        }),
                    )
                }))
                .into_any(),
        );
        div().flex().flex_col().gap_1().children(groups).into_any()
    }

    fn apply_symbology_mapping(&mut self, cx: &mut Context<Self>) {
        let Some(layer) = self
            .selected_layer
            .and_then(|id| self.map.read(cx).tree().layer(id).cloned())
        else {
            return;
        };
        let method = self.symbology_editor.method;
        let tab = self.symbology_editor.tab;
        let Some(attribute) = self.symbology_editor.attributes.get(&tab).cloned() else {
            return;
        };
        let base =
            PALETTE[self.selected_layer.map(|id| id.0 as usize).unwrap_or(0) % PALETTE.len()];
        self.update_symbology(
            |style| {
                if method == MappingMethod::Constant {
                    reset_tab(style, tab, base);
                    return;
                }
                match tab {
                    SymbologyTab::Fill => {
                        let scale = color_scale(method, &layer, &attribute, base);
                        style.points.fill = SymbolValue::Mapped(scale.clone());
                        style.polygons.fill = SymbolValue::Mapped(scale);
                    }
                    SymbologyTab::Color => {
                        let scale = color_scale(method, &layer, &attribute, base);
                        style.points.col = SymbolValue::Mapped(scale.clone());
                        style.lines.col = SymbolValue::Mapped(scale.clone());
                        style.polygons.col = SymbolValue::Mapped(scale);
                    }
                    SymbologyTab::Size => {
                        style.points.size = SymbolValue::Mapped(number_scale(
                            method,
                            &layer,
                            &attribute,
                            [4.0, 20.0],
                        ));
                        style.lines.lwd = SymbolValue::Mapped(number_scale(
                            method,
                            &layer,
                            &attribute,
                            [1.0, 6.0],
                        ));
                        style.polygons.lwd = SymbolValue::Mapped(number_scale(
                            method,
                            &layer,
                            &attribute,
                            [1.0, 4.0],
                        ));
                    }
                    SymbologyTab::Shape => {
                        style.points.shape =
                            SymbolValue::Mapped(point_shape_scale(&layer, &attribute));
                        let line_scale = line_type_scale(&layer, &attribute);
                        style.lines.lty = SymbolValue::Mapped(line_scale.clone());
                        style.polygons.lty = SymbolValue::Mapped(line_scale);
                        style.polygons.pattern =
                            SymbolValue::Mapped(pattern_scale(&layer, &attribute));
                    }
                    SymbologyTab::Alpha => {
                        let fill_scale = number_scale(method, &layer, &attribute, [0.2, 1.0]);
                        let col_scale = number_scale(method, &layer, &attribute, [0.4, 1.0]);
                        style.points.fill_alpha = SymbolValue::Mapped(fill_scale.clone());
                        style.points.col_alpha = SymbolValue::Mapped(col_scale.clone());
                        style.lines.col_alpha = SymbolValue::Mapped(col_scale.clone());
                        style.polygons.fill_alpha = SymbolValue::Mapped(fill_scale);
                        style.polygons.col_alpha = SymbolValue::Mapped(col_scale);
                    }
                    SymbologyTab::Pattern => {
                        style.polygons.pattern_col =
                            SymbolValue::Mapped(color_scale(method, &layer, &attribute, base));
                        style.polygons.pattern_size = SymbolValue::Mapped(number_scale(
                            method,
                            &layer,
                            &attribute,
                            [1.0, 4.0],
                        ));
                        style.polygons.pattern_density = SymbolValue::Mapped(number_scale(
                            method,
                            &layer,
                            &attribute,
                            [0.2, 0.9],
                        ));
                    }
                }
            },
            cx,
        );
    }

    fn update_symbology(
        &mut self,
        update: impl FnOnce(&mut LayerSymbology),
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_layer else {
            return;
        };
        let base = PALETTE[id.0 as usize % PALETTE.len()];
        let mut style = self
            .map
            .read(cx)
            .layer_symbology(id)
            .cloned()
            .unwrap_or_else(|| LayerSymbology::new(base));
        update(&mut style);
        self.map
            .update(cx, |map, cx| map.set_layer_symbology(id, style, cx));
        cx.notify();
    }

    fn adjust_number(&mut self, target: NumberTarget, delta: f32, cx: &mut Context<Self>) {
        self.update_symbology(
            |style| {
                fn adjust(value: &mut SymbolValue<f32>, delta: f32, minimum: f32, maximum: f32) {
                    let current = match value {
                        SymbolValue::Constant(current) => *current,
                        SymbolValue::Mapped(_) => 1.0,
                    };
                    *value = SymbolValue::Constant((current + delta).clamp(minimum, maximum));
                }
                match target {
                    NumberTarget::PointSize => adjust(&mut style.points.size, delta, 1.0, 64.0),
                    NumberTarget::LineWidth => adjust(&mut style.lines.lwd, delta, 0.1, 16.0),
                    NumberTarget::PolygonWidth => adjust(&mut style.polygons.lwd, delta, 0.1, 16.0),
                    NumberTarget::PatternSize => {
                        adjust(&mut style.polygons.pattern_size, delta, 0.1, 16.0)
                    }
                    NumberTarget::PatternDensity => {
                        adjust(&mut style.polygons.pattern_density, delta, 0.0, 1.0)
                    }
                    NumberTarget::FillAlpha => {
                        adjust(&mut style.points.fill_alpha, delta, 0.0, 1.0);
                        adjust(&mut style.polygons.fill_alpha, delta, 0.0, 1.0);
                    }
                    NumberTarget::ColorAlpha => {
                        adjust(&mut style.points.col_alpha, delta, 0.0, 1.0);
                        adjust(&mut style.lines.col_alpha, delta, 0.0, 1.0);
                        adjust(&mut style.polygons.col_alpha, delta, 0.0, 1.0);
                    }
                }
            },
            cx,
        );
    }

    fn prompt_symbol_image(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a point symbol image".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| {
                    this.update_symbology(
                        |style| style.points.shape = SymbolValue::Constant(PointShape::Image(path)),
                        cx,
                    );
                })
                .ok();
            }
        })
        .detach();
    }
}

#[derive(Clone, Copy)]
enum NumberTarget {
    PointSize,
    LineWidth,
    PolygonWidth,
    PatternSize,
    PatternDensity,
    FillAlpha,
    ColorAlpha,
}

fn number_row(
    label: &'static str,
    target: NumberTarget,
    cx: &mut Context<RshperApp>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(div().w_24().child(label))
        .child(
            div()
                .id(SharedString::from(format!("{label}-minus")))
                .px_1()
                .border_1()
                .border_color(BORDER)
                .child("-")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.adjust_number(target, -0.1, cx);
                })),
        )
        .child(
            div()
                .id(SharedString::from(format!("{label}-plus")))
                .px_1()
                .border_1()
                .border_color(BORDER)
                .child("+")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.adjust_number(target, 0.1, cx);
                })),
        )
        .into_any()
}

fn parameter_checkbox(
    tab: SymbologyTab,
    checked: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("enable-{}", tab.label())))
        .debug_selector(|| format!("enable-{}", tab.label()))
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .text_xs()
        .child(
            div()
                .w_3()
                .h_3()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(if checked { ACCENT } else { MUTED })
                .bg(if checked { ACCENT } else { TOOLBAR })
                .text_color(TOOLBAR)
                .child(if checked { "✓" } else { "" }),
        )
        .child(tab.label())
        .on_click(on_click)
        .into_any()
}

fn editor_button(
    label: &str,
    selector: &str,
    selected: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(SharedString::from(selector.to_string()))
        .debug_selector(|| selector.to_string())
        .px_1()
        .py_0()
        .rounded_sm()
        .text_xs()
        .border_1()
        .border_color(BORDER)
        .bg(if selected { SELECTED } else { TOOLBAR })
        .child(label.to_string())
        .on_click(on_click)
        .into_any()
}

fn section_label(label: &'static str) -> AnyElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(MUTED)
        .child(label)
        .into_any()
}

pub fn domain(layer: &VectorLayer, attribute: &str) -> [f64; 2] {
    let mut values = layer
        .features
        .iter()
        .filter_map(|feature| numeric_attribute(feature, attribute));
    let Some(first) = values.next() else {
        return [0.0, 1.0];
    };
    let (mut min, mut max) = (first, first);
    for value in values {
        min = min.min(value);
        max = max.max(value);
    }
    if min == max {
        max = min + 1.0;
    }
    [min, max]
}

pub fn color_scale(
    method: MappingMethod,
    layer: &VectorLayer,
    attribute: &str,
    base: Color,
) -> Scale<Color> {
    match method {
        MappingMethod::Constant | MappingMethod::Continuous => {
            let domain = domain(layer, attribute);
            Scale::continuous(attribute, domain, [lighten(base), base])
        }
        MappingMethod::Classified => {
            let domain = domain(layer, attribute);
            Scale::classified(
                attribute,
                vec![domain[0], domain[1] / 3.0, domain[1] * 2.0 / 3.0, domain[1]],
                vec![lighten(base), base, darken(base)],
                Some(base),
            )
        }
        MappingMethod::Discrete => {
            let values = categories(layer, attribute)
                .into_iter()
                .enumerate()
                .map(|(index, value)| (value, PALETTE[index % PALETTE.len()]))
                .collect();
            Scale::discrete(attribute, values, Some(base))
        }
    }
}

pub fn number_scale(
    method: MappingMethod,
    layer: &VectorLayer,
    attribute: &str,
    range: [f32; 2],
) -> Scale<f32> {
    let domain = domain(layer, attribute);
    match method {
        MappingMethod::Constant | MappingMethod::Continuous => {
            Scale::continuous(attribute, domain, range)
        }
        MappingMethod::Classified => Scale::classified(
            attribute,
            vec![domain[0], domain[1] / 3.0, domain[1] * 2.0 / 3.0, domain[1]],
            vec![range[0], (range[0] + range[1]) / 2.0, range[1]],
            Some(range[0]),
        ),
        MappingMethod::Discrete => {
            let values = categories(layer, attribute)
                .into_iter()
                .enumerate()
                .map(|(index, value)| {
                    let fraction = if index == 0 {
                        0.0
                    } else {
                        (index % 4) as f32 / 3.0
                    };
                    (value, range[0] + (range[1] - range[0]) * fraction)
                })
                .collect();
            Scale::discrete(attribute, values, Some(range[0]))
        }
    }
}

pub fn point_shape_scale(layer: &VectorLayer, attribute: &str) -> Scale<PointShape> {
    let shapes = [
        PointShape::Circle,
        PointShape::Square,
        PointShape::Triangle,
        PointShape::Diamond,
        PointShape::Cross,
        PointShape::Plus,
        PointShape::Star,
    ];
    let values = categories(layer, attribute)
        .into_iter()
        .enumerate()
        .map(|(index, value)| (value, shapes[index % shapes.len()].clone()))
        .collect();
    Scale::discrete(attribute, values, Some(PointShape::Circle))
}

pub fn line_type_scale(layer: &VectorLayer, attribute: &str) -> Scale<LineType> {
    let shapes = [
        LineType::Solid,
        LineType::Dashed,
        LineType::Dotted,
        LineType::DotDash,
        LineType::LongDash,
        LineType::TwoDash,
    ];
    let values = categories(layer, attribute)
        .into_iter()
        .enumerate()
        .map(|(index, value)| (value, shapes[index % shapes.len()]))
        .collect();
    Scale::discrete(attribute, values, Some(LineType::Solid))
}

pub fn pattern_scale(layer: &VectorLayer, attribute: &str) -> Scale<FillPattern> {
    let patterns = [
        FillPattern::None,
        FillPattern::Hatch,
        FillPattern::CrossHatch,
        FillPattern::Dots,
    ];
    let values = categories(layer, attribute)
        .into_iter()
        .enumerate()
        .map(|(index, value)| (value, patterns[index % patterns.len()]))
        .collect();
    Scale::discrete(attribute, values, Some(FillPattern::None))
}

pub fn attributes(layer: &VectorLayer) -> Vec<String> {
    layer
        .features
        .first()
        .map(|feature| {
            feature
                .attributes
                .iter()
                .map(|attribute| attribute.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

pub fn categories(layer: &VectorLayer, attribute: &str) -> Vec<String> {
    let mut values = layer
        .features
        .iter()
        .filter_map(|feature| {
            feature
                .attributes
                .iter()
                .find(|candidate| candidate.name == attribute)
                .map(|attribute| attribute.value.to_string())
        })
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}

pub fn lighten(color: Color) -> Color {
    Color::new(
        color.red.saturating_add((255 - color.red) / 2),
        color.green.saturating_add((255 - color.green) / 2),
        color.blue.saturating_add((255 - color.blue) / 2),
    )
}

pub fn darken(color: Color) -> Color {
    Color::new(color.red / 2, color.green / 2, color.blue / 2)
}

fn numeric_attribute(feature: &Feature, name: &str) -> Option<f64> {
    let attribute = feature
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)?;
    match attribute.value {
        AttributeValue::Integer(value) => Some(value as f64),
        AttributeValue::Real(value) => Some(value),
        AttributeValue::Text(ref value) => value.parse().ok(),
        AttributeValue::Null => None,
    }
}

fn point_shape_name(shape: &PointShape) -> &'static str {
    match shape {
        PointShape::Circle => "Circle",
        PointShape::Square => "Square",
        PointShape::Triangle => "Triangle",
        PointShape::Diamond => "Diamond",
        PointShape::Cross => "Cross",
        PointShape::Plus => "Plus",
        PointShape::Star => "Star",
        PointShape::Image(_) => "Image",
    }
}

fn line_type_name(line_type: LineType) -> &'static str {
    match line_type {
        LineType::Solid => "solid",
        LineType::Dashed => "dashed",
        LineType::Dotted => "dotted",
        LineType::DotDash => "dotdash",
        LineType::LongDash => "longdash",
        LineType::TwoDash => "twodash",
    }
}

fn pattern_name(pattern: FillPattern) -> &'static str {
    match pattern {
        FillPattern::None => "none",
        FillPattern::Hatch => "hatch",
        FillPattern::CrossHatch => "crosshatch",
        FillPattern::Dots => "dots",
    }
}

fn line_join_name(join: LineJoin) -> &'static str {
    match join {
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
        LineJoin::Miter => "miter",
    }
}

fn line_end_name(end: LineEnd) -> &'static str {
    match end {
        LineEnd::Round => "round",
        LineEnd::Butt => "butt",
        LineEnd::Square => "square",
    }
}

fn reset_tab(style: &mut LayerSymbology, tab: SymbologyTab, base: Color) {
    match tab {
        SymbologyTab::Fill => {
            style.points.fill = SymbolValue::Constant(base);
            style.polygons.fill = SymbolValue::Constant(base);
        }
        SymbologyTab::Color => {
            style.points.col = SymbolValue::Constant(base);
            style.lines.col = SymbolValue::Constant(base);
            style.polygons.col = SymbolValue::Constant(base);
        }
        SymbologyTab::Size => {
            style.points.size = SymbolValue::Constant(8.0);
            style.lines.lwd = SymbolValue::Constant(2.0);
            style.polygons.lwd = SymbolValue::Constant(1.5);
        }
        SymbologyTab::Shape => {
            style.points.shape = SymbolValue::Constant(PointShape::Circle);
            style.lines.lty = SymbolValue::Constant(LineType::Solid);
            style.polygons.lty = SymbolValue::Constant(LineType::Solid);
            style.polygons.pattern = SymbolValue::Constant(FillPattern::None);
        }
        SymbologyTab::Alpha => {
            style.points.fill_alpha = SymbolValue::Constant(1.0);
            style.points.col_alpha = SymbolValue::Constant(1.0);
            style.lines.col_alpha = SymbolValue::Constant(1.0);
            style.polygons.fill_alpha = SymbolValue::Constant(0.4);
            style.polygons.col_alpha = SymbolValue::Constant(1.0);
        }
        SymbologyTab::Pattern => {
            style.polygons.pattern_col = SymbolValue::Constant(base);
            style.polygons.pattern_size = SymbolValue::Constant(1.0);
            style.polygons.pattern_density = SymbolValue::Constant(0.5);
        }
    }
}
