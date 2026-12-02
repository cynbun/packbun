//! Open, drop or make a pack, and the recent ones.

use crate::app::App;
use crate::dialogs::NewPack;
use crate::files::Ask;
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Align2, FontId, RichText, Sense, Stroke, Ui, vec2};
use packbun_core::brand::NAME;

/// Checks which recent packs still exist, beside the window: a path on a
/// disconnected drive can take seconds to answer.
fn look_for_recent(app: &mut App) {
    let due = |t: std::time::Instant| t.elapsed() > std::time::Duration::from_secs(5);
    if !app.tools.gone_at.is_none_or(due) {
        return;
    }
    app.tools.gone_at = Some(std::time::Instant::now());
    let paths: Vec<_> = app.store.recent.iter().map(|r| r.path.clone()).collect();
    let send = app.sender();
    std::thread::spawn(move || {
        let gone = paths.into_iter().filter(|p| !p.exists()).collect();
        send.apply(move |app| app.tools.gone = gone);
    });
}

pub fn show(app: &mut App, ui: &mut Ui) {
    look_for_recent(app);
    w::title(
        ui,
        "Packs",
        "Open a Modrinth .mrpack, a CurseForge .zip, or an instance folder from Prism, MultiMC, the CurseForge app or .minecraft.",
    );
    w::scroll(ui, "home", |ui| {
        let p = pal(ui);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 148.0), Sense::click());
        let t = ui.ctx().animate_bool(r.id, r.hovered());
        ui.painter()
            .rect_filled(rect, 12.0, p.surface.lerp_to_gamma(p.accent_soft, t * 0.6));
        dashes(ui, rect, p.border_strong.lerp_to_gamma(p.accent, t));
        let logo = egui::Rect::from_center_size(rect.center() - vec2(0.0, 24.0), vec2(60.0, 60.0));
        egui::Image::new(&app.logo).paint_at(ui, logo);
        ui.painter().text(
            rect.center() + vec2(0.0, 32.0),
            Align2::CENTER_CENTER,
            // winit can't take drops on Wayland yet.
            if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some() {
                "Click to choose a pack file"
            } else {
                "Drop a pack here, or click to choose a file"
            },
            FontId::new(16.0, crate::fonts::bold()),
            p.text,
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open a pack file"));
        if r.clicked() {
            app.ask_pack();
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if w::primary(ui, "Open a pack file").clicked() {
                app.ask_pack();
            }
            if w::button(ui, "Open an instance folder").clicked() {
                app.ask(Ask::Folder, None, |app, v| {
                    if let Some(p) = v.into_iter().next() {
                        app.open_pack(p, None);
                    }
                });
            }
            if w::button(ui, "New pack").clicked() {
                app.new_pack = Some(NewPack::new(app));
            }
        });

        w::section(ui, "Recent");
        if app.store.recent.is_empty() {
            w::muted(
                ui,
                format!(
                    "Nothing yet. Packs you open show up here. {NAME} never changes a pack until you've seen what will change and where it's written."
                ),
            );
            return;
        }
        let mut open = None;
        let mut forget = None;
        for (i, rec) in app.store.recent.iter().enumerate() {
            let exists = !app.tools.gone.contains(&rec.path);
            w::card(ui, |ui| {
                ui.horizontal(|ui| {
                    app.images.icon(ui, 36.0, None, &rec.name);
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width() - 190.0);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.label(w::bold(&rec.name, 15.0));
                            ui.label(RichText::new(&rec.platform).size(12.5).color(p.text2));
                            if rec.original.is_some() {
                                w::chip(ui, "Copy", p.accent_ink);
                            }
                        });
                        let path = w::short_path(&rec.path, 84);
                        let path = if exists {
                            path
                        } else {
                            format!("{path} (not there any more)")
                        };
                        w::small(ui, path).on_hover_text(rec.path.display().to_string());
                    });
                    w::right(ui, |ui| {
                        ui.add_enabled_ui(
                            exists && !app.jobs.iter().any(|j| j.slot == Slot::Open),
                            |ui| {
                                if w::button(ui, "Open").clicked() {
                                    open = Some((rec.path.clone(), rec.original.clone()));
                                }
                            },
                        );
                        if w::quiet(ui, "Forget")
                            .on_hover_text("Takes it off this list. The file stays.")
                            .clicked()
                        {
                            forget = Some(i);
                        }
                    });
                });
            });
        }
        if let Some((p, o)) = open {
            app.open_pack(p, o);
        }
        if let Some(i) = forget {
            app.store.recent.remove(i);
        }
    });
}

/// A border of square dashes, pixel style.
fn dashes(ui: &Ui, rect: egui::Rect, c: egui::Color32) {
    let r = rect.shrink(1.0);
    let s = Stroke::new(2.0, c);
    let pt = ui.painter();
    let line = |a: egui::Pos2, b: egui::Pos2| {
        pt.extend(egui::Shape::dashed_line(&[a, b], s, 8.0, 8.0));
    };
    let m = 12.0;
    line(r.left_top() + vec2(m, 0.0), r.right_top() - vec2(m, 0.0));
    line(
        r.left_bottom() + vec2(m, 0.0),
        r.right_bottom() - vec2(m, 0.0),
    );
    line(r.left_top() + vec2(0.0, m), r.left_bottom() - vec2(0.0, m));
    line(
        r.right_top() + vec2(0.0, m),
        r.right_bottom() - vec2(0.0, m),
    );
}
