use ely_core::theme::{Density, Mode, Palette, Theme};
use gpui::{App, Hsla, rgb, rgba};

pub const CHROME_RADIUS: f32 = 7.0;
pub const CONTROL_RADIUS: f32 = 6.0;
pub const CONTENT_RADIUS: f32 = 10.0;
pub const CONTENT_SEPARATION: f32 = 8.0;
pub const SINGLE_TOOLBAR_HEIGHT: f32 = 34.0;
pub const EXPANDED_TOOLBAR_HEIGHT: f32 = 38.0;
pub const RAIL_WIDTH_DEFAULT: f32 = 186.0;
pub const RAIL_WIDTH_MIN: f32 = 168.0;
pub const RAIL_WIDTH_MAX: f32 = 320.0;
pub const COMPACT_RAIL_WIDTH: f32 = 62.0;
pub const TAB_ROW_HEIGHT: f32 = 44.0;
pub const PINNED_ROW_HEIGHT: f32 = 30.0;
pub const WORKSPACE_CONTROL_HEIGHT: f32 = 30.0;
pub const GLANCE_MARGIN_RATIO: f32 = 0.10;
pub const SETTINGS_RAIL_WIDTH: f32 = 208.0;

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn a(hex: u32) -> Hsla {
    rgba(hex).into()
}

fn dark_palette() -> Palette {
    let mut palette = Palette::dark(false);
    palette.bg = c(0x1b1b1b);
    palette.surface = c(0x202020);
    palette.sunken = c(0x171717);
    palette.overlay = c(0x262626);
    palette.hover = c(0x2c2c2c);
    palette.active = c(0x343434);
    palette.border = c(0x353535);
    palette.border_strong = c(0x4a4a4a);
    palette.fg = c(0xf1f1f3);
    palette.fg_muted = c(0x9d9da6);
    palette.fg_subtle = c(0x85858e);
    palette.fg_disabled = c(0x5c5c64);
    palette.accent = c(0xcfcfd6);
    palette.accent_hover = c(0xe1e1e6);
    palette.on_accent = c(0x17171a);
    palette.focus = c(0x9a9aa3);
    palette.link = c(0x9db7d8);
    palette.selection = a(0xcfcfd62e);
    palette.backdrop = a(0x00000073);
    palette.glass = a(0x1b1b1bcc);
    palette.tooltip_bg = c(0x303034);
    palette.tooltip_fg = c(0xf1f1f3);
    palette
}

fn light_palette() -> Palette {
    let mut palette = Palette::light(false);
    palette.bg = c(0xebebeb);
    palette.surface = c(0xffffff);
    palette.sunken = c(0xe3e3e3);
    palette.overlay = c(0xf7f7f7);
    palette.hover = c(0xe0e0e0);
    palette.active = c(0xd5d5d5);
    palette.border = c(0xd1d1d1);
    palette.border_strong = c(0xb8b8b8);
    palette.fg = c(0x19191c);
    palette.fg_muted = c(0x66666e);
    palette.fg_subtle = c(0x7c7c84);
    palette.fg_disabled = c(0xaaaab0);
    palette.accent = c(0x28282d);
    palette.accent_hover = c(0x3a3a40);
    palette.on_accent = c(0xffffff);
    palette.focus = c(0x6a6a72);
    palette.link = c(0x315f91);
    palette.selection = a(0x28282d24);
    palette.backdrop = a(0x11111359);
    palette.glass = a(0xebebebcc);
    palette.tooltip_bg = c(0x28282d);
    palette.tooltip_fg = c(0xf5f5f6);
    palette
}

pub fn install_theme(cx: &mut App) {
    Theme::set_palette(Mode::Dark, Some(dark_palette()), cx);
    Theme::set_palette(Mode::Light, Some(light_palette()), cx);
    Theme::update(cx, |theme| {
        theme.density = Density::Standard;
        theme.radius_scale = 0.72;
        theme.font_scale = 1.0;
    });
}
