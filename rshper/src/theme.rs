use gpui_kit::{
    App, Div, FontWeight,
    component::{ActiveTheme, label::Label},
    div,
    prelude::*,
};

pub fn panel_header(title: impl Into<gpui_kit::SharedString>, cx: &App) -> Div {
    div()
        .h_10()
        .px_3()
        .gap_2()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Label::new(title)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate(),
        )
}
