use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use geo_types::Geometry;
use gpui_kit::{
    AnyElement, BorderStyle, Bounds, Context, Corners, Entity, PathBuilder, PathPromptOptions,
    Pixels, SharedString, Subscription, Window,
    base::IndexPath,
    canvas,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        input::{InputEvent, InputState, NumberInput, StepAction},
        label::Label,
        select::{Select, SelectEvent, SelectItem, SelectState},
    },
    div, fill, point,
    prelude::*,
    px, quad,
};
use rshp::{
    AttributeValue, Feature, LayerId, VectorLayer,
    symbology::{
        Color, FillPattern, LayerSymbology, LineEnd, LineJoin, LineType, MappingMethod, PointShape,
        Scale, ScaleOutput, SymbolValue,
    },
};

use crate::{app::RshperApp, theme::panel_header};

type ContinuousParts = ([f64; 2], Vec<(f64, f64)>);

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

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ColorSlot {
    Constant,
    RampStart,
    RampEnd,
}

#[derive(Clone, Debug)]
pub struct AttributeItem {
    tab: SymbologyTab,
    name: SharedString,
}

impl SelectItem for AttributeItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        let selector = format!("{}-attribute-{}", self.tab.label(), self.name);
        Some(
            div()
                .debug_selector(|| selector)
                .child(self.name.clone())
                .into_any_element(),
        )
    }

    fn value(&self) -> &Self::Value {
        &self.name
    }

    fn matches(&self, query: &str) -> bool {
        self.name.to_lowercase().contains(&query.to_lowercase())
    }
}

pub struct SymbologyEditor {
    pub open: bool,
    pub tab: SymbologyTab,
    pub methods: BTreeMap<SymbologyTab, MappingMethod>,
    pub class_counts: BTreeMap<SymbologyTab, usize>,
    pub attributes: BTreeMap<SymbologyTab, String>,
    pub attribute_dropdown: Option<SymbologyTab>,
    pub attribute_selects: BTreeMap<SymbologyTab, Entity<SelectState<Vec<AttributeItem>>>>,
    pub curve_drag: Option<(SymbologyTab, usize)>,
    pub number_inputs: BTreeMap<(SymbologyTab, usize), Entity<InputState>>,
    pub color_pickers: BTreeMap<(SymbologyTab, ColorSlot), Entity<ColorPickerState>>,
    pub subscriptions: Vec<Subscription>,
    pub enabled: BTreeSet<SymbologyTab>,
    pub collapsed: BTreeSet<SymbologyTab>,
    size_inputs: BTreeMap<SizeTarget, SizeInput>,
    pub(crate) field_types: BTreeMap<LayerId, MappingFields>,
}

impl Default for SymbologyEditor {
    fn default() -> Self {
        Self {
            open: false,
            tab: SymbologyTab::Fill,
            methods: SymbologyTab::ALL
                .into_iter()
                .map(|tab| (tab, MappingMethod::Constant))
                .collect(),
            class_counts: BTreeMap::new(),
            attributes: BTreeMap::new(),
            attribute_dropdown: None,
            attribute_selects: BTreeMap::new(),
            curve_drag: None,
            number_inputs: BTreeMap::new(),
            color_pickers: BTreeMap::new(),
            subscriptions: Vec::new(),
            enabled: SymbologyTab::ALL.into_iter().collect(),
            field_types: BTreeMap::new(),
            size_inputs: BTreeMap::new(),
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

impl SymbologyEditor {
    fn reset_size_inputs(&mut self) {
        self.size_inputs.clear();
    }

    pub(crate) fn select_size_style(&mut self, style: Option<&LayerSymbology>) {
        self.reset_size_inputs();
        let method = style
            .and_then(|style| {
                [&style.points.size, &style.lines.lwd, &style.polygons.lwd]
                    .into_iter()
                    .find_map(|value| match value {
                        SymbolValue::Constant(_) => None,
                        SymbolValue::Mapped(scale) => Some(match scale {
                            Scale::Continuous { .. } => MappingMethod::Continuous,
                            Scale::Classified { .. } => MappingMethod::Classified,
                            Scale::Discrete { .. } => MappingMethod::Discrete,
                        }),
                    })
            })
            .unwrap_or(MappingMethod::Constant);
        self.methods.insert(SymbologyTab::Size, method);
    }
}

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

    pub(crate) fn render_symbology_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let tabs = SymbologyTab::ALL
            .into_iter()
            .filter(|tab| enabled.contains(tab))
            .collect::<Vec<_>>();
        let sections = tabs
            .into_iter()
            .map(|tab| self.render_symbology_section(id, &fields, tab, window, cx))
            .collect::<Vec<_>>();

        let theme = cx.theme();
        div()
            .id("symbology-panel")
            .w_80()
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .child(
                panel_header(format!("Symbology · {layer_name}"), cx).child(
                    Button::new("symbology-close")
                        .ghost()
                        .xsmall()
                        .label("Hide")
                        .debug_selector(|| "symbology-close".into())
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
                    .border_color(cx.theme().border)
                    .children(SymbologyTab::ALL.map(|tab| {
                        let checked = self.symbology_editor.enabled.contains(&tab);
                        parameter_checkbox(
                            tab,
                            checked,
                            cx.listener(move |this, checked, _, cx| {
                                if *checked {
                                    this.symbology_editor.enabled.insert(tab);
                                } else {
                                    this.symbology_editor.enabled.remove(&tab);
                                    if this.symbology_editor.attribute_dropdown == Some(tab) {
                                        this.symbology_editor.attribute_dropdown = None;
                                    }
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapsed = self.symbology_editor.collapsed.contains(&tab);
        let content = if collapsed {
            None
        } else {
            Some(self.render_mapping_controls(id, fields, tab, window, cx))
        };
        div()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new(SharedString::from(format!("section-{}", tab.label())))
                    .ghost()
                    .small()
                    .w_full()
                    .px_3()
                    .accessibility_label(tab.label())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap_2()
                            .child(div().w_3().child(if collapsed { "▸" } else { "▾" }))
                            .child(
                                Label::new(tab.label()).font_weight(gpui_kit::FontWeight::SEMIBOLD),
                            ),
                    )
                    .debug_selector(|| format!("section-{}", tab.label()))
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let method = self
            .symbology_editor
            .methods
            .get(&tab)
            .copied()
            .unwrap_or(MappingMethod::Constant);
        let filtered_fields = if method == MappingMethod::Constant {
            fields.to_vec()
        } else {
            self.map
                .read(cx)
                .tree()
                .layer(id)
                .map(|layer| {
                    self.symbology_editor
                        .field_types
                        .entry(id)
                        .or_insert_with(|| MappingFields::new(layer))
                        .available(method)
                        .to_vec()
                })
                .unwrap_or_default()
        };
        let fields = filtered_fields.as_slice();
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
        let mapping = div().flex().flex_wrap().gap_1().children(
            MappingMethod::ALL
                .into_iter()
                .filter(|mapping| {
                    tab != SymbologyTab::Shape
                        || matches!(mapping, MappingMethod::Constant | MappingMethod::Discrete)
                })
                .map(|mapping| {
                    editor_button(
                        mapping.label(),
                        &format!("{}-mapping-{}", tab.label(), mapping.label()),
                        mapping == method,
                        cx.listener(move |this, _, _, cx| {
                            this.symbology_editor.tab = tab;
                            this.symbology_editor.methods.insert(tab, mapping);
                            this.apply_symbology_mapping(cx);
                        }),
                    )
                }),
        );
        let selected_attribute = self.symbology_editor.attributes.get(&tab).cloned();
        let attributes = (method != MappingMethod::Constant).then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(section_label("Attribute"))
                .child(self.attribute_select(tab, fields, selected_attribute, window, cx))
        });
        let attribute_for_editor = self.symbology_editor.attributes.get(&tab).cloned();
        let controls = match method {
            MappingMethod::Constant => match tab {
                SymbologyTab::Fill | SymbologyTab::Color => {
                    self.render_color_controls(id, tab, window, cx)
                }
                SymbologyTab::Size => self.render_size_controls(id, window, cx),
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
                    .child(self.render_color_controls(id, tab, window, cx))
                    .child(number_row("Pattern size", NumberTarget::PatternSize, cx))
                    .child(number_row(
                        "Pattern density",
                        NumberTarget::PatternDensity,
                        cx,
                    ))
                    .into_any(),
            },
            MappingMethod::Continuous => self.render_continuous_editor(id, tab, window, cx),
            MappingMethod::Classified => {
                self.render_classified_editor(id, attribute_for_editor, tab, window, cx)
            }
            MappingMethod::Discrete => {
                self.render_discrete_editor(id, attribute_for_editor, tab, cx)
            }
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_1()
            .pb_2()
            .child(mapping)
            .children(attributes)
            .child(controls)
            .into_any()
    }

    fn attribute_select(
        &mut self,
        tab: SymbologyTab,
        fields: &[String],
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = fields
            .iter()
            .map(|name| AttributeItem {
                tab,
                name: name.clone().into(),
            })
            .collect::<Vec<_>>();
        let selected = selected.map(SharedString::from);
        let selected_index = selected.as_ref().and_then(|selected| {
            fields
                .iter()
                .position(|field| field == selected)
                .map(|index| IndexPath::default().row(index))
        });
        let state = self
            .symbology_editor
            .attribute_selects
            .get(&tab)
            .cloned()
            .unwrap_or_else(|| {
                let state = cx.new(|cx| {
                    SelectState::new(items.clone(), selected_index, window, cx).searchable(true)
                });
                let subscription = cx.subscribe_in(&state, window, move |this, _, event, _, cx| {
                    let SelectEvent::Confirm(value) = event;
                    this.symbology_editor.tab = tab;
                    if let Some(value) = value {
                        this.symbology_editor
                            .attributes
                            .insert(tab, value.to_string());
                    }
                    this.apply_symbology_mapping(cx);
                });
                self.symbology_editor.subscriptions.push(subscription);
                self.symbology_editor
                    .attribute_selects
                    .insert(tab, state.clone());
                state
            });
        state.update(cx, |state, cx| {
            state.set_items(items, window, cx);
            if let Some(selected) = &selected {
                state.set_selected_value(selected, window, cx);
            } else {
                state.set_selected_index(None, window, cx);
            }
        });
        div()
            .debug_selector(|| format!("{}-attribute-select", tab.label()))
            .child(
                Select::new(&state)
                    .small()
                    .w_full()
                    .accessibility_label("Attribute"),
            )
            .into_any_element()
    }

    fn render_continuous_editor(
        &mut self,
        id: LayerId,
        tab: SymbologyTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((domain, curve)) = self.continuous_curve(id, tab, cx) else {
            return div().child("No continuous mapping").into_any();
        };
        let canvas_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let layout_bounds = canvas_bounds.clone();
        let paint_curve = curve.clone();
        let accent = cx.theme().primary;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label("Curve"))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h_24()
                    .rounded_sm()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                layout_bounds.set(Some(bounds));
                            },
                            move |bounds, _, window, _| {
                                let mut path = PathBuilder::stroke(px(1.5));
                                for (index, stop) in paint_curve.iter().enumerate() {
                                    let position = curve_screen_position(bounds, *stop);
                                    if index == 0 {
                                        path.move_to(position);
                                    } else {
                                        path.line_to(position);
                                    }
                                }
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, accent);
                                }
                                for stop in &paint_curve {
                                    let center = curve_screen_position(bounds, *stop);
                                    let radius = px(3.0);
                                    window.paint_quad(quad(
                                        Bounds {
                                            origin: point(center.x - radius, center.y - radius),
                                            size: gpui_kit::size(radius * 2.0, radius * 2.0),
                                        },
                                        Corners::all(radius),
                                        accent,
                                        px(0.0),
                                        accent,
                                        BorderStyle::default(),
                                    ));
                                }
                            },
                        )
                        .size_full(),
                    )
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener({
                            let canvas_bounds = canvas_bounds.clone();
                            move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                let Some(bounds) = canvas_bounds.get() else {
                                    return;
                                };
                                let mut curve = curve.clone();
                                let position = curve_value_at(bounds, event.position);
                                let nearest = curve
                                    .iter()
                                    .enumerate()
                                    .map(|(index, stop)| {
                                        let distance = (stop.0 - position.0).powi(2)
                                            + (stop.1 - position.1).powi(2);
                                        (index, distance)
                                    })
                                    .min_by(|left, right| left.1.total_cmp(&right.1))
                                    .filter(|(_, distance)| *distance < 0.01)
                                    .map(|(index, _)| index);
                                let index = nearest.unwrap_or_else(|| {
                                    let index = curve
                                        .iter()
                                        .position(|stop| stop.0 > position.0)
                                        .unwrap_or(curve.len());
                                    curve.insert(index, position);
                                    index
                                });
                                this.update_continuous_curve(tab, curve, cx);
                                this.symbology_editor.curve_drag = Some((tab, index));
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(
                        move |this, event: &gpui_kit::MouseMoveEvent, _, cx| {
                            if !event.dragging() {
                                return;
                            }
                            let Some(bounds) = canvas_bounds.get() else {
                                return;
                            };
                            let Some((drag_tab, index)) = this.symbology_editor.curve_drag else {
                                return;
                            };
                            let Some((_, mut curve)) = this.continuous_curve(id, drag_tab, cx)
                            else {
                                return;
                            };
                            if index >= curve.len() {
                                return;
                            }
                            let (x, y) = curve_value_at(bounds, event.position);
                            curve[index].0 = if index == 0 {
                                0.0
                            } else if index == curve.len() - 1 {
                                1.0
                            } else {
                                x.clamp(curve[index - 1].0 + 0.001, curve[index + 1].0 - 0.001)
                            };
                            curve[index].1 = y;
                            this.update_continuous_curve(drag_tab, curve, cx);
                        },
                    ))
                    .on_mouse_up(
                        gpui_kit::MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.symbology_editor.curve_drag = None;
                        }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{:.2} → {:.2}", domain[0], domain[1])),
            )
            .children(
                matches!(
                    tab,
                    SymbologyTab::Fill | SymbologyTab::Color | SymbologyTab::Pattern
                )
                .then(|| self.render_ramp_controls(id, tab, window, cx)),
            )
            .into_any()
    }

    fn continuous_curve(
        &self,
        id: LayerId,
        tab: SymbologyTab,
        cx: &Context<Self>,
    ) -> Option<ContinuousParts> {
        let style = self.map.read(cx).layer_symbology(id)?;
        match tab {
            SymbologyTab::Fill => continuous_parts(&style.points.fill),
            SymbologyTab::Color => continuous_parts(&style.points.col),
            SymbologyTab::Size => continuous_parts(&style.points.size),
            SymbologyTab::Alpha => continuous_parts(&style.points.fill_alpha),
            SymbologyTab::Pattern => continuous_parts(&style.polygons.pattern_col),
            SymbologyTab::Shape => None,
        }
    }

    pub(crate) fn update_continuous_curve(
        &mut self,
        tab: SymbologyTab,
        curve: Vec<(f64, f64)>,
        cx: &mut Context<Self>,
    ) {
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    set_continuous_curve(&mut style.points.fill, &curve);
                    set_continuous_curve(&mut style.polygons.fill, &curve);
                }
                SymbologyTab::Color => {
                    set_continuous_curve(&mut style.points.col, &curve);
                    set_continuous_curve(&mut style.lines.col, &curve);
                    set_continuous_curve(&mut style.polygons.col, &curve);
                }
                SymbologyTab::Size => {
                    set_continuous_curve(&mut style.points.size, &curve);
                    set_continuous_curve(&mut style.lines.lwd, &curve);
                    set_continuous_curve(&mut style.polygons.lwd, &curve);
                }
                SymbologyTab::Alpha => {
                    set_continuous_curve(&mut style.points.fill_alpha, &curve);
                    set_continuous_curve(&mut style.polygons.fill_alpha, &curve);
                    set_continuous_curve(&mut style.points.col_alpha, &curve);
                    set_continuous_curve(&mut style.lines.col_alpha, &curve);
                    set_continuous_curve(&mut style.polygons.col_alpha, &curve);
                }
                SymbologyTab::Pattern => {
                    set_continuous_curve(&mut style.polygons.pattern_col, &curve);
                    set_continuous_curve(&mut style.polygons.pattern_size, &curve);
                    set_continuous_curve(&mut style.polygons.pattern_density, &curve);
                }
                SymbologyTab::Shape => {}
            },
            cx,
        );
    }

    fn render_classified_editor(
        &mut self,
        id: LayerId,
        attribute: Option<String>,
        tab: SymbologyTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(attribute) = attribute else {
            return div().child("No numeric attribute").into_any();
        };
        let Some((breaks, value_count)) = self.classified_parts(id, tab, cx) else {
            return div().child("No classified mapping").into_any();
        };
        let counts = self
            .selected_layer
            .and_then(|id| self.map.read(cx).tree().layer(id))
            .map(|layer| histogram(layer, &attribute, value_count))
            .unwrap_or_default();
        let class_count = value_count;
        let accent = cx.theme().primary;
        let histogram_canvas = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let maximum = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
                let width = f32::from(bounds.size.width) / counts.len().max(1) as f32;
                let height = f32::from(bounds.size.height);
                for (index, count) in counts.iter().enumerate() {
                    let bar_height = height * (*count as f32 / maximum);
                    let x = f32::from(bounds.origin.x) + index as f32 * width;
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(px(x + 1.0), bounds.bottom_right().y - px(bar_height)),
                            size: gpui_kit::size(px((width - 2.0).max(1.0)), px(bar_height)),
                        },
                        accent.opacity(0.5),
                    ));
                }
            },
        )
        .w_full()
        .h_16()
        .rounded_sm()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background);
        let mut intervals = Vec::new();
        for (index, interval) in breaks.windows(2).enumerate() {
            let label = classified_value_label(self.map.read(cx).layer_symbology(id), tab, index);
            intervals.push(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().w_4().text_xs().child((index + 1).to_string()))
                    .child(self.class_break_input(tab, index, interval[0], window, cx))
                    .child(self.class_break_input(tab, index + 1, interval[1], window, cx))
                    .child(editor_button(
                        &label,
                        &format!("{}-class-value-{index}", tab.label()),
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.cycle_classified_value(tab, index, cx);
                        }),
                    )),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(section_label("Classes"))
                    .child(
                        Button::new(format!("{}-classes-minus", tab.label()))
                            .ghost()
                            .xsmall()
                            .label("-")
                            .debug_selector(|| format!("{}-classes-minus", tab.label()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_classified_count(
                                    tab,
                                    class_count.saturating_sub(1).max(1),
                                    cx,
                                );
                            })),
                    )
                    .child(class_count.to_string())
                    .child(
                        Button::new(format!("{}-classes-plus", tab.label()))
                            .ghost()
                            .xsmall()
                            .label("+")
                            .debug_selector(|| format!("{}-classes-plus", tab.label()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_classified_count(tab, (class_count + 1).min(12), cx);
                            })),
                    ),
            )
            .child(histogram_canvas)
            .children(intervals)
            .children(
                matches!(
                    tab,
                    SymbologyTab::Fill | SymbologyTab::Color | SymbologyTab::Pattern
                )
                .then(|| self.render_ramp_controls(id, tab, window, cx)),
            )
            .into_any()
    }

    fn render_ramp_controls(
        &mut self,
        id: LayerId,
        tab: SymbologyTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((start, end)) = self.ramp_colors(id, tab, cx) else {
            return div().into_any();
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(section_label("Ramp"))
            .child(self.color_picker(tab, ColorSlot::RampStart, start, window, cx))
            .child(self.color_picker(tab, ColorSlot::RampEnd, end, window, cx))
            .into_any()
    }

    fn color_picker(
        &mut self,
        tab: SymbologyTab,
        slot: ColorSlot,
        color: Color,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self
            .symbology_editor
            .color_pickers
            .get(&(tab, slot))
            .cloned()
            .unwrap_or_else(|| {
                let state =
                    cx.new(|cx| ColorPickerState::new(window, cx).default_value(color.gpui(1.0)));
                let subscription = cx.subscribe_in(&state, window, move |this, _, event, _, cx| {
                    let ColorPickerEvent::Change(color) = event;
                    let Some(color) = color.map(color_from_gpui) else {
                        return;
                    };
                    match slot {
                        ColorSlot::Constant => this.set_constant_color(tab, color, cx),
                        ColorSlot::RampStart => this.set_ramp_color(tab, true, color, cx),
                        ColorSlot::RampEnd => this.set_ramp_color(tab, false, color, cx),
                    }
                });
                self.symbology_editor.subscriptions.push(subscription);
                self.symbology_editor
                    .color_pickers
                    .insert((tab, slot), state.clone());
                state
            });
        ColorPicker::new(&state).small().into_any_element()
    }

    fn set_constant_color(&mut self, tab: SymbologyTab, color: Color, cx: &mut Context<Self>) {
        self.update_symbology(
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
    }

    fn ramp_colors(
        &self,
        id: LayerId,
        tab: SymbologyTab,
        cx: &Context<Self>,
    ) -> Option<(Color, Color)> {
        let style = self.map.read(cx).layer_symbology(id)?;
        match tab {
            SymbologyTab::Fill => ramp_endpoints(&style.points.fill),
            SymbologyTab::Color => ramp_endpoints(&style.points.col),
            SymbologyTab::Pattern => ramp_endpoints(&style.polygons.pattern_col),
            _ => None,
        }
    }

    pub(crate) fn set_ramp_color(
        &mut self,
        tab: SymbologyTab,
        start: bool,
        color: Color,
        cx: &mut Context<Self>,
    ) {
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    set_ramp_endpoint(&mut style.points.fill, start, color);
                    set_ramp_endpoint(&mut style.polygons.fill, start, color);
                }
                SymbologyTab::Color => {
                    set_ramp_endpoint(&mut style.points.col, start, color);
                    set_ramp_endpoint(&mut style.lines.col, start, color);
                    set_ramp_endpoint(&mut style.polygons.col, start, color);
                }
                SymbologyTab::Pattern => {
                    set_ramp_endpoint(&mut style.polygons.pattern_col, start, color);
                }
                _ => {}
            },
            cx,
        );
    }

    fn classified_parts(
        &self,
        id: LayerId,
        tab: SymbologyTab,
        cx: &Context<Self>,
    ) -> Option<(Vec<f64>, usize)> {
        let style = self.map.read(cx).layer_symbology(id)?;
        match tab {
            SymbologyTab::Fill => classified_parts(&style.points.fill),
            SymbologyTab::Color => classified_parts(&style.points.col),
            SymbologyTab::Size => classified_parts(&style.points.size),
            SymbologyTab::Alpha => classified_parts(&style.points.fill_alpha),
            SymbologyTab::Pattern => classified_parts(&style.polygons.pattern_col),
            SymbologyTab::Shape => None,
        }
    }

    fn set_classified_count(&mut self, tab: SymbologyTab, count: usize, cx: &mut Context<Self>) {
        self.symbology_editor.tab = tab;
        self.symbology_editor.class_counts.insert(tab, count);
        self.symbology_editor
            .number_inputs
            .retain(|(input_tab, _), _| *input_tab != tab);
        self.apply_symbology_mapping(cx);
    }

    fn class_break_input(
        &mut self,
        tab: SymbologyTab,
        index: usize,
        value: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self
            .symbology_editor
            .number_inputs
            .get(&(tab, index))
            .cloned()
            .unwrap_or_else(|| {
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(format!("{value:.3}"))
                        .step(0.1)
                });
                let subscription =
                    cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            let value = state.read(cx).value();
                            if let Ok(value) = value.parse::<f64>() {
                                this.update_classified_break(tab, index, value, cx);
                            }
                        }
                    });
                self.symbology_editor.subscriptions.push(subscription);
                self.symbology_editor
                    .number_inputs
                    .insert((tab, index), state.clone());
                state
            });
        NumberInput::new(&state).small().h_8().into_any_element()
    }

    fn update_classified_break(
        &mut self,
        tab: SymbologyTab,
        index: usize,
        value: f64,
        cx: &mut Context<Self>,
    ) {
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    set_classified_break(&mut style.points.fill, index, value);
                    set_classified_break(&mut style.polygons.fill, index, value);
                }
                SymbologyTab::Color => {
                    set_classified_break(&mut style.points.col, index, value);
                    set_classified_break(&mut style.lines.col, index, value);
                    set_classified_break(&mut style.polygons.col, index, value);
                }
                SymbologyTab::Size => {
                    set_classified_break(&mut style.points.size, index, value);
                    set_classified_break(&mut style.lines.lwd, index, value);
                    set_classified_break(&mut style.polygons.lwd, index, value);
                }
                SymbologyTab::Alpha => {
                    set_classified_break(&mut style.points.fill_alpha, index, value);
                    set_classified_break(&mut style.polygons.fill_alpha, index, value);
                    set_classified_break(&mut style.points.col_alpha, index, value);
                    set_classified_break(&mut style.lines.col_alpha, index, value);
                    set_classified_break(&mut style.polygons.col_alpha, index, value);
                }
                SymbologyTab::Pattern => {
                    set_classified_break(&mut style.polygons.pattern_col, index, value);
                    set_classified_break(&mut style.polygons.pattern_size, index, value);
                    set_classified_break(&mut style.polygons.pattern_density, index, value);
                }
                SymbologyTab::Shape => {}
            },
            cx,
        );
    }

    fn cycle_classified_value(&mut self, tab: SymbologyTab, index: usize, cx: &mut Context<Self>) {
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    cycle_classified(&mut style.points.fill, index, next_color);
                    cycle_classified(&mut style.polygons.fill, index, next_color);
                }
                SymbologyTab::Color => {
                    cycle_classified(&mut style.points.col, index, next_color);
                    cycle_classified(&mut style.lines.col, index, next_color);
                    cycle_classified(&mut style.polygons.col, index, next_color);
                }
                SymbologyTab::Size => {
                    cycle_classified(&mut style.points.size, index, next_size);
                    cycle_classified(&mut style.lines.lwd, index, next_size);
                    cycle_classified(&mut style.polygons.lwd, index, next_size);
                }
                SymbologyTab::Alpha => {
                    cycle_classified(&mut style.points.fill_alpha, index, next_alpha);
                    cycle_classified(&mut style.polygons.fill_alpha, index, next_alpha);
                    cycle_classified(&mut style.points.col_alpha, index, next_alpha);
                    cycle_classified(&mut style.lines.col_alpha, index, next_alpha);
                    cycle_classified(&mut style.polygons.col_alpha, index, next_alpha);
                }
                SymbologyTab::Pattern => {
                    cycle_classified(&mut style.polygons.pattern_col, index, next_color);
                    cycle_classified(&mut style.polygons.pattern_size, index, next_size);
                    cycle_classified(&mut style.polygons.pattern_density, index, next_alpha);
                }
                SymbologyTab::Shape => {}
            },
            cx,
        );
    }

    fn render_discrete_editor(
        &mut self,
        id: LayerId,
        attribute: Option<String>,
        tab: SymbologyTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(attribute) = attribute else {
            return div().child("No discrete attribute").into_any();
        };
        let Some(layer) = self
            .selected_layer
            .and_then(|id| self.map.read(cx).tree().layer(id).cloned())
        else {
            return div().child("No layer").into_any();
        };
        let categories = categories(&layer, &attribute);
        let rows = categories.into_iter().map(|category| {
            let label = discrete_value_label(self.map.read(cx).layer_symbology(id), tab, &category);
            let selector = format!("{}-value-{category}", tab.label());
            let category_for_click = category.clone();
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().text_xs().child(category))
                .child(editor_button(
                    &label,
                    &selector,
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.cycle_discrete_value(tab, category_for_click.clone(), cx);
                    }),
                ))
        });
        div().flex().flex_col().gap_1().children(rows).into_any()
    }

    pub(crate) fn cycle_discrete_value(
        &mut self,
        tab: SymbologyTab,
        category: String,
        cx: &mut Context<Self>,
    ) {
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    cycle_discrete(&mut style.points.fill, &category, next_color);
                    cycle_discrete(&mut style.polygons.fill, &category, next_color);
                }
                SymbologyTab::Color => {
                    cycle_discrete(&mut style.points.col, &category, next_color);
                    cycle_discrete(&mut style.lines.col, &category, next_color);
                    cycle_discrete(&mut style.polygons.col, &category, next_color);
                }
                SymbologyTab::Size => {
                    cycle_discrete(&mut style.points.size, &category, next_size);
                    cycle_discrete(&mut style.lines.lwd, &category, next_size);
                    cycle_discrete(&mut style.polygons.lwd, &category, next_size);
                }
                SymbologyTab::Shape => {
                    cycle_discrete(&mut style.points.shape, &category, next_point_shape);
                    cycle_discrete(&mut style.lines.lty, &category, next_line_type);
                    cycle_discrete(&mut style.polygons.lty, &category, next_line_type);
                    cycle_discrete(&mut style.polygons.pattern, &category, next_pattern);
                }
                SymbologyTab::Alpha => {
                    cycle_discrete(&mut style.points.fill_alpha, &category, next_alpha);
                    cycle_discrete(&mut style.polygons.fill_alpha, &category, next_alpha);
                    cycle_discrete(&mut style.points.col_alpha, &category, next_alpha);
                    cycle_discrete(&mut style.lines.col_alpha, &category, next_alpha);
                    cycle_discrete(&mut style.polygons.col_alpha, &category, next_alpha);
                }
                SymbologyTab::Pattern => {
                    cycle_discrete(&mut style.polygons.pattern_col, &category, next_color);
                    cycle_discrete(&mut style.polygons.pattern_size, &category, next_size);
                    cycle_discrete(&mut style.polygons.pattern_density, &category, next_alpha);
                }
            },
            cx,
        );
    }

    fn render_color_controls(
        &mut self,
        id: LayerId,
        tab: SymbologyTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = self
            .map
            .read(cx)
            .layer_symbology(id)
            .and_then(|style| match tab {
                SymbologyTab::Fill => constant_color(&style.points.fill),
                SymbologyTab::Color => constant_color(&style.points.col),
                SymbologyTab::Pattern => constant_color(&style.polygons.pattern_col),
                _ => None,
            })
            .unwrap_or(PALETTE[id.0 as usize % PALETTE.len()]);
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(section_label("Color"))
            .child(self.color_picker(tab, ColorSlot::Constant, color, window, cx))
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
                    Button::new("custom-image")
                        .ghost()
                        .xsmall()
                        .label("Image...")
                        .debug_selector(|| "custom-image".into())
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

    pub(crate) fn apply_symbology_mapping(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_layer else {
            return;
        };
        let tree = self.map.read(cx).shared_tree();
        let Some(layer) = tree.layer(id) else { return };
        let tab = self.symbology_editor.tab;
        let method = self
            .symbology_editor
            .methods
            .get(&tab)
            .copied()
            .unwrap_or(MappingMethod::Constant);
        let base =
            PALETTE[self.selected_layer.map(|id| id.0 as usize).unwrap_or(0) % PALETTE.len()];
        if tab == SymbologyTab::Size {
            self.symbology_editor.reset_size_inputs();
        }
        if method == MappingMethod::Constant {
            self.update_symbology(|style| reset_tab(style, tab, base), cx);
            return;
        }
        let available = self
            .symbology_editor
            .field_types
            .entry(id)
            .or_insert_with(|| MappingFields::new(layer))
            .available(method);
        let attribute = self
            .symbology_editor
            .attributes
            .get(&tab)
            .filter(|attribute| available.contains(attribute))
            .cloned()
            .or_else(|| available.first().cloned());
        let Some(attribute) = attribute else {
            return;
        };
        self.symbology_editor
            .attributes
            .insert(tab, attribute.clone());
        let class_count = self
            .symbology_editor
            .class_counts
            .get(&tab)
            .copied()
            .unwrap_or(3);
        self.update_symbology(
            |style| match tab {
                SymbologyTab::Fill => {
                    let scale =
                        color_scale_with_classes(method, layer, &attribute, base, class_count);
                    style.points.fill = SymbolValue::Mapped(scale.clone());
                    style.polygons.fill = SymbolValue::Mapped(scale);
                }
                SymbologyTab::Color => {
                    let scale =
                        color_scale_with_classes(method, layer, &attribute, base, class_count);
                    style.points.col = SymbolValue::Mapped(scale.clone());
                    style.lines.col = SymbolValue::Mapped(scale.clone());
                    style.polygons.col = SymbolValue::Mapped(scale);
                }
                SymbologyTab::Size => {
                    style.points.size = SymbolValue::Mapped(number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [4.0, 20.0],
                    ));
                    style.lines.lwd = SymbolValue::Mapped(number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [1.0, 6.0],
                    ));
                    style.polygons.lwd = SymbolValue::Mapped(number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [1.0, 4.0],
                    ));
                }
                SymbologyTab::Shape => {
                    style.points.shape = SymbolValue::Mapped(point_shape_scale(layer, &attribute));
                    let line_scale = line_type_scale(layer, &attribute);
                    style.lines.lty = SymbolValue::Mapped(line_scale.clone());
                    style.polygons.lty = SymbolValue::Mapped(line_scale);
                    style.polygons.pattern = SymbolValue::Mapped(pattern_scale(layer, &attribute));
                }
                SymbologyTab::Alpha => {
                    let fill_scale = number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [0.2, 1.0],
                    );
                    let col_scale = number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [0.4, 1.0],
                    );
                    style.points.fill_alpha = SymbolValue::Mapped(fill_scale.clone());
                    style.points.col_alpha = SymbolValue::Mapped(col_scale.clone());
                    style.lines.col_alpha = SymbolValue::Mapped(col_scale.clone());
                    style.polygons.fill_alpha = SymbolValue::Mapped(fill_scale);
                    style.polygons.col_alpha = SymbolValue::Mapped(col_scale);
                }
                SymbologyTab::Pattern => {
                    style.polygons.pattern_col = SymbolValue::Mapped(color_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        base,
                        class_count,
                    ));
                    style.polygons.pattern_size = SymbolValue::Mapped(number_scale_with_classes(
                        method,
                        layer,
                        &attribute,
                        class_count,
                        [1.0, 4.0],
                    ));
                    style.polygons.pattern_density =
                        SymbolValue::Mapped(number_scale_with_classes(
                            method,
                            layer,
                            &attribute,
                            class_count,
                            [0.2, 0.9],
                        ));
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

    fn render_size_controls(
        &mut self,
        id: LayerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let map = self.map.read(cx);
        let Some(layer) = map.layer(id) else {
            return div().into_any();
        };
        let mut targets = BTreeSet::new();
        for feature in &layer.features {
            SizeTarget::collect(&feature.geometry, &mut targets);
            if targets.len() == 3 {
                break;
            }
        }
        let values = targets
            .into_iter()
            .map(|target| (target, target.current(map.layer_symbology(id))))
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(values.into_iter().map(|(target, current)| {
                let input = self
                    .symbology_editor
                    .size_inputs
                    .entry(target)
                    .or_insert_with(|| {
                        let state = cx.new(|cx| {
                            InputState::new(window, cx)
                                .default_value(current.to_string())
                                .step_by(|value, action, _| match action {
                                    StepAction::Decrement if value <= 0.5 => value.max(0.0) / 2.0,
                                    _ => 0.5,
                                })
                                .validate(|text, _| {
                                    let mut decimal = false;
                                    text.strip_prefix('-').unwrap_or(text).bytes().all(|byte| {
                                        byte.is_ascii_digit()
                                            || (byte == b'.'
                                                && !std::mem::replace(&mut decimal, true))
                                    })
                                })
                        });
                        let subscription = cx.subscribe_in(
                            &state,
                            window,
                            move |this, state, event, window, cx| {
                                if this.selected_layer != Some(id)
                                    || !matches!(
                                        event,
                                        InputEvent::Change
                                            | InputEvent::Blur
                                            | InputEvent::PressEnter { .. }
                                    )
                                {
                                    return;
                                }
                                let text = state.read(cx).value();
                                let value = text
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|value| value.is_finite() && *value > 0.0);
                                let current = target.current(this.map.read(cx).layer_symbology(id));
                                if let Some(value) = value {
                                    if value != current {
                                        this.update_symbology(
                                            |style| {
                                                *target.value_mut(style) =
                                                    SymbolValue::Constant(value);
                                            },
                                            cx,
                                        );
                                    }
                                } else if !matches!(event, InputEvent::Change) {
                                    state.update(cx, |state, cx| {
                                        state.set_value(current.to_string(), window, cx)
                                    });
                                }
                            },
                        );
                        SizeInput {
                            state,
                            _subscription: subscription,
                        }
                    });
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(Label::new(target.label()).text_sm())
                    .child(
                        div().debug_selector(|| target.selector().into()).child(
                            NumberInput::new(&input.state)
                                .w(px(144.0))
                                .accessibility_label(target.label()),
                        ),
                    )
            }))
            .into_any()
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

fn color_from_gpui(color: gpui_kit::Hsla) -> Color {
    let color = color.to_rgb();
    let channel = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::new(channel(color.r), channel(color.g), channel(color.b))
}

fn constant_color(value: &SymbolValue<Color>) -> Option<Color> {
    match value {
        SymbolValue::Constant(color) => Some(*color),
        _ => None,
    }
}

fn ramp_endpoints(value: &SymbolValue<Color>) -> Option<(Color, Color)> {
    match value {
        SymbolValue::Mapped(Scale::Continuous { range, .. }) => Some((range[0], range[1])),
        SymbolValue::Mapped(Scale::Classified { values, .. }) => {
            Some((*values.first()?, *values.last()?))
        }
        SymbolValue::Mapped(Scale::Discrete { values, .. }) => {
            Some((*values.first_key_value()?.1, *values.last_key_value()?.1))
        }
        _ => None,
    }
}

fn set_ramp_endpoint(value: &mut SymbolValue<Color>, start: bool, color: Color) {
    let (mut first, mut last) = match ramp_endpoints(value) {
        Some(endpoints) => endpoints,
        None => return,
    };
    if start {
        first = color;
    } else {
        last = color;
    }
    match value {
        SymbolValue::Mapped(Scale::Continuous { range, .. }) => *range = [first, last],
        SymbolValue::Mapped(Scale::Classified { values, .. }) => {
            let count = values.len();
            for (index, value) in values.iter_mut().enumerate() {
                let fraction = index as f64 / count.saturating_sub(1).max(1) as f64;
                *value = first.interpolate(&last, fraction);
            }
        }
        SymbolValue::Mapped(Scale::Discrete { values, .. }) => {
            let count = values.len();
            for (index, value) in values.values_mut().enumerate() {
                let fraction = index as f64 / count.saturating_sub(1).max(1) as f64;
                *value = first.interpolate(&last, fraction);
            }
        }
        _ => {}
    }
}

fn classified_parts<T>(value: &SymbolValue<T>) -> Option<(Vec<f64>, usize)> {
    match value {
        SymbolValue::Mapped(Scale::Classified { breaks, values, .. }) => {
            Some((breaks.clone(), values.len()))
        }
        _ => None,
    }
}

fn classified_value_label(
    style: Option<&LayerSymbology>,
    tab: SymbologyTab,
    index: usize,
) -> String {
    let Some(style) = style else {
        return String::new();
    };
    match tab {
        SymbologyTab::Fill => color_class_label(&style.points.fill, index),
        SymbologyTab::Color => color_class_label(&style.points.col, index),
        SymbologyTab::Size => number_class_label(&style.points.size, index),
        SymbologyTab::Alpha => number_class_label(&style.points.fill_alpha, index),
        SymbologyTab::Pattern => color_class_label(&style.polygons.pattern_col, index),
        SymbologyTab::Shape => String::new(),
    }
}

fn discrete_value_label(
    style: Option<&LayerSymbology>,
    tab: SymbologyTab,
    category: &str,
) -> String {
    let Some(style) = style else {
        return String::new();
    };
    match tab {
        SymbologyTab::Fill => color_discrete_label(&style.points.fill, category),
        SymbologyTab::Color => color_discrete_label(&style.points.col, category),
        SymbologyTab::Size => number_discrete_label(&style.points.size, category),
        SymbologyTab::Shape => shape_discrete_label(&style.points.shape, category),
        SymbologyTab::Alpha => number_discrete_label(&style.points.fill_alpha, category),
        SymbologyTab::Pattern => color_discrete_label(&style.polygons.pattern_col, category),
    }
}

fn color_class_label(value: &SymbolValue<Color>, index: usize) -> String {
    match value {
        SymbolValue::Mapped(Scale::Classified { values, .. }) => values
            .get(index)
            .map(|color| format!("#{:06x}", color.hex()))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn number_class_label(value: &SymbolValue<f32>, index: usize) -> String {
    match value {
        SymbolValue::Mapped(Scale::Classified { values, .. }) => values
            .get(index)
            .map(|value| format!("{value:.2}"))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn color_discrete_label(value: &SymbolValue<Color>, category: &str) -> String {
    match value {
        SymbolValue::Mapped(Scale::Discrete { values, .. }) => values
            .get(category)
            .map(|color| format!("#{:06x}", color.hex()))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn number_discrete_label(value: &SymbolValue<f32>, category: &str) -> String {
    match value {
        SymbolValue::Mapped(Scale::Discrete { values, .. }) => values
            .get(category)
            .map(|value| format!("{value:.2}"))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn shape_discrete_label(value: &SymbolValue<PointShape>, category: &str) -> String {
    match value {
        SymbolValue::Mapped(Scale::Discrete { values, .. }) => values
            .get(category)
            .map(|shape| point_shape_name(shape).to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn set_classified_break<T>(value: &mut SymbolValue<T>, index: usize, value_to_set: f64) {
    if let SymbolValue::Mapped(Scale::Classified { breaks, .. }) = value
        && index < breaks.len()
    {
        let minimum = if index == 0 {
            f64::MIN
        } else {
            breaks[index - 1] + 0.001
        };
        let maximum = if index + 1 == breaks.len() {
            f64::MAX
        } else {
            breaks[index + 1] - 0.001
        };
        if minimum <= maximum {
            breaks[index] = value_to_set.clamp(minimum, maximum);
        }
    }
}

fn cycle_classified<T: Clone>(value: &mut SymbolValue<T>, index: usize, next: fn(T) -> T) {
    if let SymbolValue::Mapped(Scale::Classified { values, .. }) = value
        && let Some(current) = values.get_mut(index)
    {
        *current = next(current.clone());
    }
}

fn cycle_discrete<T: Clone>(value: &mut SymbolValue<T>, category: &str, next: fn(T) -> T) {
    if let SymbolValue::Mapped(Scale::Discrete { values, .. }) = value
        && let Some(current) = values.get_mut(category)
    {
        *current = next(current.clone());
    }
}

fn next_color(color: Color) -> Color {
    let index = PALETTE
        .iter()
        .position(|candidate| *candidate == color)
        .map(|index| index + 1)
        .unwrap_or(0);
    PALETTE[index % PALETTE.len()]
}

fn next_size(value: f32) -> f32 {
    const VALUES: [f32; 6] = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    VALUES
        .iter()
        .copied()
        .find(|candidate| *candidate > value)
        .unwrap_or(VALUES[0])
}

fn next_alpha(value: f32) -> f32 {
    const VALUES: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
    VALUES
        .iter()
        .copied()
        .find(|candidate| *candidate > value)
        .unwrap_or(VALUES[0])
}

fn next_point_shape(shape: PointShape) -> PointShape {
    const VALUES: [PointShape; 7] = [
        PointShape::Circle,
        PointShape::Square,
        PointShape::Triangle,
        PointShape::Diamond,
        PointShape::Cross,
        PointShape::Plus,
        PointShape::Star,
    ];
    let index = VALUES
        .iter()
        .position(|candidate| *candidate == shape)
        .map(|index| index + 1)
        .unwrap_or(0);
    VALUES[index % VALUES.len()].clone()
}

fn next_line_type(line_type: LineType) -> LineType {
    const VALUES: [LineType; 6] = [
        LineType::Solid,
        LineType::Dashed,
        LineType::Dotted,
        LineType::DotDash,
        LineType::LongDash,
        LineType::TwoDash,
    ];
    let index = VALUES
        .iter()
        .position(|candidate| *candidate == line_type)
        .map(|index| index + 1)
        .unwrap_or(0);
    VALUES[index % VALUES.len()]
}

fn next_pattern(pattern: FillPattern) -> FillPattern {
    const VALUES: [FillPattern; 4] = [
        FillPattern::None,
        FillPattern::Hatch,
        FillPattern::CrossHatch,
        FillPattern::Dots,
    ];
    let index = VALUES
        .iter()
        .position(|candidate| *candidate == pattern)
        .map(|index| index + 1)
        .unwrap_or(0);
    VALUES[index % VALUES.len()]
}

pub(crate) struct MappingFields {
    numeric: Vec<String>,
    discrete: Vec<String>,
}

impl MappingFields {
    fn new(layer: &VectorLayer) -> Self {
        let fields = attributes(layer);
        let mut kinds: BTreeMap<&str, u8> =
            fields.iter().map(|field| (field.as_str(), 0)).collect();
        const INTEGER: u8 = 1;
        const REAL: u8 = 2;
        const TEXT: u8 = 4;
        for attribute in layer
            .features
            .iter()
            .flat_map(|feature| &feature.attributes)
        {
            if let Some(kind) = kinds.get_mut(attribute.name.as_str()) {
                *kind |= match attribute.value {
                    AttributeValue::Null => 0,
                    AttributeValue::Integer(_) => INTEGER,
                    AttributeValue::Real(_) => REAL,
                    AttributeValue::Text(_) => TEXT,
                };
            }
        }
        let mut numeric = Vec::new();
        let mut discrete = Vec::new();
        for field in &fields {
            let kind = kinds[field.as_str()];
            if kind != 0 && kind & TEXT == 0 {
                numeric.push(field.clone());
            }
            if kind != 0 && kind & REAL == 0 {
                discrete.push(field.clone());
            }
        }
        Self { numeric, discrete }
    }

    fn available(&self, method: MappingMethod) -> &[String] {
        match method {
            MappingMethod::Continuous | MappingMethod::Classified => &self.numeric,
            MappingMethod::Discrete => &self.discrete,
            MappingMethod::Constant => &[],
        }
    }
}

fn histogram(layer: &VectorLayer, attribute: &str, bins: usize) -> Vec<usize> {
    let bins = bins.max(1);
    let domain = domain(layer, attribute);
    let mut counts = vec![0; bins];
    for value in layer
        .features
        .iter()
        .filter_map(|feature| numeric_attribute(feature, attribute))
    {
        let fraction = ((value - domain[0]) / (domain[1] - domain[0])).clamp(0.0, 1.0);
        let index = ((fraction * bins as f64) as usize).min(bins - 1);
        counts[index] += 1;
    }
    counts
}

fn continuous_parts<T>(value: &SymbolValue<T>) -> Option<ContinuousParts> {
    match value {
        SymbolValue::Mapped(Scale::Continuous { domain, curve, .. }) => {
            Some((*domain, curve.clone()))
        }
        _ => None,
    }
}

fn set_continuous_curve<T>(value: &mut SymbolValue<T>, curve: &[(f64, f64)]) {
    if let SymbolValue::Mapped(Scale::Continuous { curve: current, .. }) = value {
        *current = curve.to_vec();
    }
}

fn curve_screen_position(bounds: Bounds<Pixels>, value: (f64, f64)) -> gpui_kit::Point<Pixels> {
    let x = f32::from(bounds.origin.x) + value.0 as f32 * f32::from(bounds.size.width);
    let y = f32::from(bounds.bottom_right().y) - value.1 as f32 * f32::from(bounds.size.height);
    point(px(x), px(y))
}

fn curve_value_at(bounds: Bounds<Pixels>, position: gpui_kit::Point<Pixels>) -> (f64, f64) {
    let width = f32::from(bounds.size.width).max(1.0);
    let height = f32::from(bounds.size.height).max(1.0);
    let x = (f32::from(position.x - bounds.origin.x) / width).clamp(0.0, 1.0);
    let y = (f32::from(bounds.bottom_right().y - position.y) / height).clamp(0.0, 1.0);
    (x as f64, y as f64)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SizeTarget {
    Point,
    Line,
    Polygon,
}

struct SizeInput {
    state: Entity<InputState>,
    _subscription: Subscription,
}

impl SizeTarget {
    fn collect(geometry: &Geometry<f64>, targets: &mut BTreeSet<Self>) {
        let target = match geometry {
            Geometry::Point(_) | Geometry::MultiPoint(_) => Self::Point,
            Geometry::Line(_) | Geometry::LineString(_) | Geometry::MultiLineString(_) => {
                Self::Line
            }
            Geometry::Polygon(_)
            | Geometry::MultiPolygon(_)
            | Geometry::Rect(_)
            | Geometry::Triangle(_) => Self::Polygon,
            Geometry::GeometryCollection(collection) => {
                for geometry in &collection.0 {
                    Self::collect(geometry, targets);
                }
                return;
            }
        };
        targets.insert(target);
    }

    fn label(self) -> &'static str {
        match self {
            Self::Point => "Point size",
            Self::Line => "Line width",
            Self::Polygon => "Polygon width",
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::Point => "size-point-input",
            Self::Line => "size-line-input",
            Self::Polygon => "size-polygon-input",
        }
    }

    fn current(self, style: Option<&LayerSymbology>) -> f32 {
        let (value, default) = match self {
            Self::Point => (style.map(|style| &style.points.size), 8.0),
            Self::Line => (style.map(|style| &style.lines.lwd), 2.0),
            Self::Polygon => (style.map(|style| &style.polygons.lwd), 1.5),
        };
        match value {
            Some(SymbolValue::Constant(value)) => *value,
            _ => default,
        }
    }

    fn value_mut(self, style: &mut LayerSymbology) -> &mut SymbolValue<f32> {
        match self {
            Self::Point => &mut style.points.size,
            Self::Line => &mut style.lines.lwd,
            Self::Polygon => &mut style.polygons.lwd,
        }
    }
}

#[derive(Clone, Copy)]
enum NumberTarget {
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
            Button::new(SharedString::from(format!("{label}-minus")))
                .outline()
                .with_size(px(32.0))
                .w(px(34.0))
                .label("−")
                .debug_selector(|| format!("{label}-minus"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.adjust_number(target, -0.1, cx);
                })),
        )
        .child(
            Button::new(SharedString::from(format!("{label}-plus")))
                .outline()
                .with_size(px(32.0))
                .w(px(34.0))
                .label("+")
                .debug_selector(|| format!("{label}-plus"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.adjust_number(target, 0.1, cx);
                })),
        )
        .into_any()
}

fn parameter_checkbox(
    tab: SymbologyTab,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    Checkbox::new(SharedString::from(format!("enable-{}", tab.label())))
        .label(tab.label())
        .checked(checked)
        .debug_selector(|| format!("enable-{}", tab.label()))
        .on_change(move |checked, window, cx| on_change(checked, window, cx))
        .into_any_element()
}

fn editor_button(
    label: &str,
    selector: &str,
    selected: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let button = Button::new(SharedString::from(selector.to_string()))
        .xsmall()
        .label(label.to_string())
        .debug_selector(|| selector.to_string())
        .on_click(on_click);
    if selected {
        button.primary().into_any_element()
    } else {
        button.ghost().into_any_element()
    }
}

fn section_label(label: &'static str) -> AnyElement {
    Label::new(label)
        .text_xs()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .into_any_element()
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

pub fn color_scale_with_classes(
    method: MappingMethod,
    layer: &VectorLayer,
    attribute: &str,
    base: Color,
    class_count: usize,
) -> Scale<Color> {
    if method != MappingMethod::Classified {
        return color_scale(method, layer, attribute, base);
    }
    let class_count = class_count.max(1);
    let values = (0..class_count)
        .map(|index| {
            let fraction = index as f64 / class_count.saturating_sub(1).max(1) as f64;
            lighten(base).interpolate(&base, fraction)
        })
        .collect();
    Scale::classified(
        attribute,
        class_breaks(domain(layer, attribute), class_count),
        values,
        Some(base),
    )
}

fn class_breaks(domain: [f64; 2], count: usize) -> Vec<f64> {
    let count = count.max(1);
    (0..=count)
        .map(|index| domain[0] + (domain[1] - domain[0]) * index as f64 / count as f64)
        .collect()
}

pub fn number_scale_with_classes(
    method: MappingMethod,
    layer: &VectorLayer,
    attribute: &str,
    class_count: usize,
    range: [f32; 2],
) -> Scale<f32> {
    let domain = domain(layer, attribute);
    match method {
        MappingMethod::Constant | MappingMethod::Continuous => {
            Scale::continuous(attribute, domain, range)
        }
        MappingMethod::Classified => {
            let class_count = class_count.max(1);
            let values = (0..class_count)
                .map(|index| {
                    let fraction = index as f64 / class_count.saturating_sub(1).max(1) as f64;
                    range[0].interpolate(&range[1], fraction)
                })
                .collect();
            Scale::classified(
                attribute,
                class_breaks(domain, class_count),
                values,
                Some(range[0]),
            )
        }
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
