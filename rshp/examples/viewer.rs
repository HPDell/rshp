use std::{ffi::OsStr, path::PathBuf};

use gpui_kit::{
    App, Bounds, WindowBounds, WindowOptions, application, init, open_window, prelude::*, px, size,
};
use rshp::{LoadOptions, MapView, VectorDataset};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let info_only = first.as_deref() == Some(OsStr::new("--info"));
    let path = if info_only { args.next() } else { first }
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/demo.geojson")
        });
    let options = LoadOptions {
        source_crs: Some("EPSG:4326".into()),
        ..LoadOptions::default()
    };
    let dataset = match VectorDataset::open_with_options(&path, options) {
        Ok(dataset) => dataset,
        Err(error) => {
            eprintln!("failed to load {}: {error}", path.display());
            std::process::exit(1);
        }
    };

    if info_only {
        println!("file: {}", dataset.path.display());
        println!("CRS: {}", dataset.target_crs);
        println!("layers: {}", dataset.layers.len());
        println!("features: {}", dataset.feature_count);
        println!("repaired geometries: {}", dataset.repaired_count);
        println!("bounds: {:?}", dataset.bounds);
        return;
    }

    application().run(move |cx: &mut App| {
        init(cx);
        let bounds = Bounds::centered(None, size(px(1100.0), px(760.0)), cx);
        open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            },
            cx,
            move |_, cx| cx.new(|_| MapView::new(dataset)),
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
