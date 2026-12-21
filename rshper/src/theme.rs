use gpui::Rgba;

pub const fn zed_rgb(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub const BACKGROUND: Rgba = zed_rgb(0xdcdcdd);
pub const TOOLBAR: Rgba = zed_rgb(0xfafafa);
pub const PANEL: Rgba = zed_rgb(0xebebec);
pub const EDITOR: Rgba = zed_rgb(0xfafafa);
pub const BORDER: Rgba = zed_rgb(0xc9c9ca);
pub const BORDER_VARIANT: Rgba = zed_rgb(0xdfdfe0);
pub const HOVER: Rgba = zed_rgb(0xdfdfe0);
pub const SELECTED: Rgba = zed_rgb(0xcbcdf6);
pub const INFO_BACKGROUND: Rgba = zed_rgb(0xe2e2fa);
pub const TEXT: Rgba = zed_rgb(0x242529);
pub const MUTED: Rgba = zed_rgb(0x58585a);
pub const PLACEHOLDER: Rgba = zed_rgb(0x7e8086);
pub const ACCENT: Rgba = zed_rgb(0x5c78e2);
