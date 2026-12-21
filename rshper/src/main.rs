mod app;
mod crs;
mod symbology;
mod theme;

use std::path::PathBuf;

use app::RshperApp;
use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};

fn main() {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            move |window, cx| {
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
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
