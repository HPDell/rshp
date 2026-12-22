mod app;
mod crs;
mod symbology;
mod theme;

use std::path::PathBuf;

use app::RshperApp;
use gpui_kit::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, application,
    assets::Assets, init, open_window, prelude::*, px, size,
};

fn main() {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);
    application().with_assets(Assets).run(move |cx: &mut App| {
        init(cx);
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("rshper".into()),
                    ..TitlebarOptions::default()
                }),
                window_decorations: Some(WindowDecorations::Client),
                is_movable: true,
                app_owns_titlebar_drag: true,
                is_resizable: true,
                is_minimizable: true,
                window_min_size: Some(size(px(720.0), px(480.0))),
                app_id: Some("rshper".into()),
                ..WindowOptions::default()
            },
            cx,
            move |window, cx| {
                window.set_client_inset(px(6.0));
                window.set_window_title("rshper");
                cx.new(|cx| {
                    let mut app = RshperApp::new(cx);
                    if let Some(path) = initial_path {
                        app.open_and_report(path, cx);
                    }
                    app
                })
            },
        )
        .unwrap();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
