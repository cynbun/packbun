//! Small building blocks the pages share.

use crate::fonts;
use crate::theme::pal;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText, Role,
    Sense, Stroke, Ui, WidgetInfo, vec2,
};

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, fonts::bold()))
}

/// The main action of a page or dialog.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (x, f) in [
            (&mut w.inactive, 1.0),
            (&mut w.hovered, 0.88),
            (&mut w.active, 0.8),
        ] {
            x.weak_bg_fill = p.accent.lerp_to_gamma(p.surface, 1.0 - f);
            x.bg_stroke = Stroke::NONE;
            x.fg_stroke.color = p.on_accent;
        }
        ui.add(egui::Button::new(bold(text, 14.5).color(p.on_accent)))
    })
    .inner
}

/// For actions that overwrite something.
pub fn danger(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    ui.add(egui::Button::new(bold(text, 14.5).color(p.bad)).stroke(Stroke::new(1.0, p.bad)))
}

pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text))
}

/// A text button without a frame.
pub fn quiet(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    ui.add(egui::Button::new(RichText::new(text).color(p.accent_ink)).frame_when_inactive(false))
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    let c = pal(ui).text2;
    ui.add(egui::Label::new(RichText::new(text).color(c)).wrap())
}

pub fn small(ui: &mut Ui, text: impl Into<String>) -> Response {
    let c = pal(ui).text2;
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(c)).wrap())
}

/// Text people may want to copy (errors, paths).
pub fn copyable(ui: &mut Ui, text: impl Into<String>, color: Color32) -> Response {
    ui.add(
        egui::Label::new(RichText::new(text).color(color))
            .wrap()
            .selectable(true),
    )
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_in(ui, pal(ui).border, add)
}

pub fn card_in<R>(ui: &mut Ui, border: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(pal(ui).surface)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A coloured label, for sides, kinds and severities.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let font = FontId::new(12.0, fonts::bold());
    let g = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = g.size() + vec2(14.0, 5.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let bg = pal(ui).surface.lerp_to_gamma(color, 0.14);
    ui.painter().rect_filled(rect, 5.0, bg);
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, color);
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    r
}

/// Page title and one line under it.
pub fn title(ui: &mut Ui, title: &str, sub: &str) {
    ui.heading(title);
    if !sub.is_empty() {
        muted(ui, sub);
    }
    ui.add_space(10.0);
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(bold(text, 16.0));
}

/// The scrolling part of a page.
pub fn scroll<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Room for the scroll bar.
            ui.set_max_width(ui.available_width() - 12.0);
            let r = add(ui);
            ui.add_space(24.0);
            r
        })
        .inner
}

/// A bar at the bottom of a page for its actions.
pub fn action_bar(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let p = pal(ui);
    egui::Panel::bottom(egui::Id::unique(id))
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(p.bg)
                .inner_margin(Margin::symmetric(0, 12)),
        )
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(
                r.x_range(),
                r.top() - 12.0,
                Stroke::new(1.0, pal(ui).border),
            );
            ui.horizontal(add);
        });
}

/// A row of text, without the height buttons need.
pub fn text_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.spacing_mut().button_padding = vec2(4.0, 1.0);
        ui.horizontal_wrapped(add);
    });
}

/// Things at the right end of a row.
pub fn right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), add);
}

/// Same, in a row whose parts line up at the top.
pub fn right_top(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Min), add);
}

pub fn search_field(ui: &mut Ui, id: &str, text: &mut String, hint: &str, width: f32) -> Response {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .id(egui::Id::unique(id))
            .hint_text(hint)
            .desired_width(width)
            .margin(Margin::symmetric(10, 8)),
    );
    let name = hint.to_string();
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
    r
}

/// Notes about what was skipped, such as missing CurseForge data.
pub fn notes(ui: &mut Ui, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    ui.add_space(6.0);
    for n in notes {
        small(ui, format!("Note: {n}"));
    }
}

pub fn failed(ui: &mut Ui, what: &str, error: &str) {
    let bad = pal(ui).bad;
    card_in(ui, bad, |ui| {
        ui.label(bold(what, 15.0).color(bad));
        let c = pal(ui).text;
        copyable(ui, error, c);
    });
}

/// `1 file`, `3 files`
pub fn n(count: usize, word: &str) -> String {
    packbun_core::report::plural(count, word)
}

/// A long path shortened in the middle so its end stays readable.
pub fn short_path(p: &std::path::Path, max: usize) -> String {
    let s = p.display().to_string();
    let count = s.chars().count();
    if count <= max {
        return s;
    }
    let head = max / 3;
    let tail = max.saturating_sub(head + 1);
    let a: String = s.chars().take(head).collect();
    let b: String = s.chars().skip(count - tail).collect();
    format!("{a}…{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_keep_their_end() {
        let p = std::path::Path::new("aaaaaaaaaabbbbbbbbbbcccccccccc.mrpack");
        let s = short_path(p, 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.ends_with(".mrpack"));
        assert_eq!(short_path(std::path::Path::new("short"), 20), "short");
    }
}
