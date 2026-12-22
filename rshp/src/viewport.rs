use geo_types::Coord;
use gpui_kit::{Bounds, Pixels, Point, Size, point, px};

use crate::MapBounds;

const MIN_SCALE: f64 = 1e-9;
const MAX_SCALE: f64 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub center: Coord<f64>,
    pub pixels_per_unit: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            center: Coord { x: 0.0, y: 0.0 },
            pixels_per_unit: 1.0,
        }
    }
}

impl Viewport {
    pub fn fit(&mut self, map_bounds: MapBounds, size: Size<Pixels>, padding: f32) {
        let width = map_bounds.max.x - map_bounds.min.x;
        let height = map_bounds.max.y - map_bounds.min.y;
        let available_width = (f32::from(size.width) - padding * 2.0).max(1.0) as f64;
        let available_height = (f32::from(size.height) - padding * 2.0).max(1.0) as f64;
        let x_scale = if width > 0.0 {
            available_width / width
        } else {
            MAX_SCALE
        };
        let y_scale = if height > 0.0 {
            available_height / height
        } else {
            MAX_SCALE
        };

        self.center = map_bounds.center();
        self.pixels_per_unit = x_scale.min(y_scale).clamp(MIN_SCALE, MAX_SCALE);
    }

    pub fn pan_by(&mut self, delta: Point<Pixels>) {
        self.center.x -= f32::from(delta.x) as f64 / self.pixels_per_unit;
        self.center.y += f32::from(delta.y) as f64 / self.pixels_per_unit;
    }

    pub fn zoom_at(&mut self, factor: f64, position: Point<Pixels>, bounds: Bounds<Pixels>) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }

        let anchor = self.screen_to_map(position, bounds);
        let new_scale = (self.pixels_per_unit * factor).clamp(MIN_SCALE, MAX_SCALE);
        let local = position - bounds.origin;
        let half_width = f32::from(bounds.size.width) as f64 / 2.0;
        let half_height = f32::from(bounds.size.height) as f64 / 2.0;
        self.center.x = anchor.x - (f32::from(local.x) as f64 - half_width) / new_scale;
        self.center.y = anchor.y + (f32::from(local.y) as f64 - half_height) / new_scale;
        self.pixels_per_unit = new_scale;
    }

    pub fn map_to_screen(&self, coordinate: Coord<f64>, bounds: Bounds<Pixels>) -> Point<Pixels> {
        let x = f32::from(bounds.origin.x)
            + f32::from(bounds.size.width) / 2.0
            + ((coordinate.x - self.center.x) * self.pixels_per_unit) as f32;
        let y = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.0
            - ((coordinate.y - self.center.y) * self.pixels_per_unit) as f32;
        point(px(x), px(y))
    }

    pub fn screen_to_map(&self, position: Point<Pixels>, bounds: Bounds<Pixels>) -> Coord<f64> {
        let local = position - bounds.origin;
        Coord {
            x: self.center.x
                + (f32::from(local.x) - f32::from(bounds.size.width) / 2.0) as f64
                    / self.pixels_per_unit,
            y: self.center.y
                - (f32::from(local.y) - f32::from(bounds.size.height) / 2.0) as f64
                    / self.pixels_per_unit,
        }
    }

    pub fn visible_bounds(&self, bounds: Bounds<Pixels>) -> MapBounds {
        let top_left = self.screen_to_map(bounds.origin, bounds);
        let bottom_right = self.screen_to_map(bounds.bottom_right(), bounds);
        MapBounds {
            min: Coord {
                x: top_left.x,
                y: bottom_right.y,
            },
            max: Coord {
                x: bottom_right.x,
                y: top_left.y,
            },
        }
    }
}
