use std::path::PathBuf;

use gpui::{MouseButton, ScrollDelta, ScrollWheelEvent, TestAppContext, point, px};
use rshp::{MapView, VectorDataset};

#[gpui::test]
fn pan_zoom_and_fit(cx: &mut TestAppContext) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/demo.geojson");
    let dataset = VectorDataset::open(path).unwrap();
    let expected_center = dataset.bounds.center();
    let (view, cx) = cx.add_window_view(|_, _| MapView::new(dataset));

    let initial = cx.read(|cx| view.read(cx).viewport());
    assert!((initial.center.x - expected_center.x).abs() < 1e-6);
    assert!((initial.center.y - expected_center.y).abs() < 1e-6);

    let start = point(px(400.0), px(400.0));
    let end = point(px(500.0), px(450.0));
    cx.simulate_mouse_move(start, None, Default::default());
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());

    let panned = cx.read(|cx| view.read(cx).viewport());
    assert!((panned.center.x - (initial.center.x - 100.0 / initial.pixels_per_unit)).abs() < 1e-6);
    assert!((panned.center.y - (initial.center.y + 50.0 / initial.pixels_per_unit)).abs() < 1e-6);
    assert_eq!(panned.pixels_per_unit, initial.pixels_per_unit);

    cx.simulate_event(ScrollWheelEvent {
        position: point(px(400.0), px(400.0)),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..Default::default()
    });
    let zoomed = cx.read(|cx| view.read(cx).viewport());
    let expected_scale = panned.pixels_per_unit * 0.6f64.exp();
    assert!((zoomed.pixels_per_unit - expected_scale).abs() < 1e-6);
    assert_ne!(zoomed.center, panned.center);

    let fit_bounds = cx.debug_bounds("Fit").expect("Fit button bounds");
    let zoom_in_bounds = cx.debug_bounds("+").expect("zoom in button bounds");
    let zoom_out_bounds = cx.debug_bounds("-").expect("zoom out button bounds");
    let (width, height) = cx.update(|window, _| {
        (
            f32::from(window.bounds().size.width),
            f32::from(window.bounds().size.height),
        )
    });
    assert!(f32::from(zoom_in_bounds.origin.x) > width - 80.0);
    assert!(f32::from(zoom_in_bounds.origin.y) > height / 2.0);
    assert!(zoom_in_bounds.origin.y < zoom_out_bounds.origin.y);
    assert!(zoom_out_bounds.origin.y < fit_bounds.origin.y);
    cx.simulate_click(fit_bounds.center(), Default::default());
    let fitted = cx.read(|cx| view.read(cx).viewport());
    assert!((fitted.center.x - initial.center.x).abs() < 1e-6);
    assert!((fitted.center.y - initial.center.y).abs() < 1e-6);
    assert!((fitted.pixels_per_unit - initial.pixels_per_unit).abs() < 1e-6);
}
