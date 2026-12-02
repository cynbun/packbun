//! Colours and spacing. Pink accent, neutral greys, light and dark.

use crate::fonts;
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, vec2,
};

pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub surface3: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub accent: Color32,
    /// Accent for text on a plain background.
    pub accent_ink: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    pub accent_soft: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub bad: Color32,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub static DARK: Palette = Palette {
    bg: c(0x161618),
    side: c(0x1b1b1e),
    surface: c(0x212124),
    surface2: c(0x29292d),
    surface3: c(0x333338),
    border: c(0x323237),
    border_strong: c(0x4a4a52),
    text: c(0xf2f2f4),
    text2: c(0xb4b4bc),
    text3: c(0x92929b),
    accent: c(0xff6f91),
    accent_ink: c(0xff8fab),
    on_accent: c(0x2a0912),
    accent_soft: c(0x3a2229),
    ok: c(0x52c48c),
    warn: c(0xe3b25a),
    bad: c(0xff7070),
};

pub static LIGHT: Palette = Palette {
    bg: c(0xf3f3f5),
    side: c(0xeaeaee),
    surface: c(0xffffff),
    surface2: c(0xf6f6f8),
    surface3: c(0xe6e6eb),
    border: c(0xdedee4),
    border_strong: c(0xbcbcc6),
    text: c(0x1c1c1f),
    text2: c(0x55555f),
    text3: c(0x65656f),
    accent: c(0xff6f91),
    accent_ink: c(0xb82c53),
    on_accent: c(0x2a0912),
    accent_soft: c(0xffe3ea),
    ok: c(0x146c39),
    warn: c(0x865206),
    bad: c(0xbd2c2c),
};

pub fn of(ctx: &egui::Context) -> &'static Palette {
    match ctx.theme() {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

pub fn pal(ui: &egui::Ui) -> &'static Palette {
    of(ui.ctx())
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts::definitions());
    for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |s| style(s, p));
    }
}

fn style(s: &mut egui::Style, p: &Palette) {
    let prop = |size| FontId::new(size, FontFamily::Proportional);
    s.text_styles = [
        (TextStyle::Small, prop(12.5)),
        (TextStyle::Body, prop(14.5)),
        (TextStyle::Button, prop(14.5)),
        (TextStyle::Heading, FontId::new(24.0, fonts::bold())),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
    s.spacing.item_spacing = vec2(8.0, 8.0);
    s.spacing.button_padding = vec2(14.0, 7.0);
    s.spacing.interact_size = vec2(36.0, 34.0);
    s.spacing.icon_width = 18.0;
    s.spacing.icon_width_inner = 10.0;
    s.spacing.icon_spacing = 8.0;
    s.spacing.combo_width = 120.0;
    s.spacing.menu_margin = Margin::same(6);
    s.spacing.scroll.floating = true;
    s.spacing.scroll.bar_width = 9.0;
    s.interaction.selectable_labels = false;
    s.animation_time = 0.12;

    let v = &mut s.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = p.surface2;
    v.text_edit_bg_color = Some(p.surface2);
    v.faint_bg_color = p.surface2;
    v.code_bg_color = p.surface2;
    v.hyperlink_color = p.accent_ink;
    v.error_fg_color = p.bad;
    v.warn_fg_color = p.warn;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.5, p.accent_ink);
    v.weak_text_color = Some(p.text2);
    v.override_text_color = None;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    let r = CornerRadius::same(7);
    let w = &mut v.widgets;
    for x in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        x.corner_radius = r;
        x.expansion = 0.0;
        x.fg_stroke = Stroke::new(1.5, p.text);
        x.bg_stroke = Stroke::new(1.0, p.border);
        x.bg_fill = p.surface3;
        x.weak_bg_fill = p.surface3;
    }
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.inactive.weak_bg_fill = p.surface2;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.open.bg_stroke = Stroke::new(1.0, p.accent);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        for p in [&DARK, &LIGHT] {
            for bg in [p.bg, p.side, p.surface, p.surface2] {
                for (name, fg) in [
                    ("text", p.text),
                    ("text2", p.text2),
                    ("text3", p.text3),
                    ("accent_ink", p.accent_ink),
                    ("warn", p.warn),
                    ("bad", p.bad),
                    ("ok", p.ok),
                ] {
                    let c = contrast(fg, bg);
                    assert!(c >= 4.4, "{name} {fg:?} on {bg:?}: {c}");
                }
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
        }
    }
}
