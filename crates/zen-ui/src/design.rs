use ely_core::theme::{Density, Mode, Palette, Theme};
use gpui::{App, Hsla, rgb, rgba};

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn a(hex: u32) -> Hsla {
    rgba(hex).into()
}

fn dark_palette() -> Palette {
    let mut palette = Palette::dark(false);
    palette.bg = c(0x111113);
    palette.surface = c(0x1b1b1f);
    palette.sunken = c(0x17171a);
    palette.overlay = c(0x242429);
    palette.hover = c(0x28282d);
    palette.active = c(0x323237);
    palette.border = c(0x303034);
    palette.border_strong = c(0x44444a);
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
    palette.glass = a(0x17171ac9);
    palette.tooltip_bg = c(0x303034);
    palette.tooltip_fg = c(0xf1f1f3);
    palette
}

fn light_palette() -> Palette {
    let mut palette = Palette::light(false);
    palette.bg = c(0xf2f2f3);
    palette.surface = c(0xffffff);
    palette.sunken = c(0xececee);
    palette.overlay = c(0xffffff);
    palette.hover = c(0xe6e6e9);
    palette.active = c(0xdbdbe0);
    palette.border = c(0xd7d7dc);
    palette.border_strong = c(0xbfbfc6);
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
    palette.glass = a(0xf2f2f3cc);
    palette.tooltip_bg = c(0x28282d);
    palette.tooltip_fg = c(0xf5f5f6);
    palette
}

pub fn install_theme(cx: &mut App) {
    Theme::set_palette(Mode::Dark, Some(dark_palette()), cx);
    Theme::set_palette(Mode::Light, Some(light_palette()), cx);
    Theme::update(cx, |theme| {
        theme.density = Density::Standard;
        theme.radius_scale = 0.9;
        theme.font_scale = 1.0;
    });
}
