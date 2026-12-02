//! The full list: search, filter, remove, export.

use crate::app::{App, Row, looked_up};
use crate::files;
use crate::jobs::Slot;
use crate::review::{Review, Tone, line};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Align2, FontId, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use packbun_core::ListFormat;
use packbun_core::cmd::{add, modlist};
use packbun_core::model::Kind;
use packbun_core::report::size;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct State {
    pub search: String,
    kind: Option<Kind>,
    side: Option<&'static str>,
    pub picked: BTreeSet<usize>,
}

const ROW: f32 = 52.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(ui, "Mods and files", "");
    let s = &mut app.view.mods;
    let mut export = None;
    ui.horizontal(|ui| {
        let f = w::search_field(
            ui,
            "modsearch",
            &mut s.search,
            "Search name, file or id",
            260.0,
        );
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            f.request_focus();
        }
        egui::ComboBox::from_id_salt("kind")
            .selected_text(match s.kind {
                None => "Everything".to_string(),
                Some(k) => plural_kind(k),
            })
            .width(130.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.kind, None, "Everything");
                for k in [
                    Kind::Mod,
                    Kind::ResourcePack,
                    Kind::ShaderPack,
                    Kind::DataPack,
                    Kind::Other,
                ] {
                    if o.pack.count(k) > 0 {
                        ui.selectable_value(&mut s.kind, Some(k), plural_kind(k));
                    }
                }
            });
        egui::ComboBox::from_id_salt("side")
            .selected_text(match s.side {
                None => "Any side",
                Some("client") => "Client only",
                Some("server") => "Server only",
                Some(_) => "Both sides",
            })
            .width(120.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.side, None, "Any side");
                ui.selectable_value(&mut s.side, Some("client"), "Client only");
                ui.selectable_value(&mut s.side, Some("server"), "Server only");
                ui.selectable_value(&mut s.side, Some("both"), "Both sides");
            });
        w::right(ui, |ui| {
            egui::ComboBox::from_id_salt("export")
                .selected_text("Save list")
                .width(100.0)
                .show_ui(ui, |ui| {
                    for (f, name, ext) in [
                        (ListFormat::Md, "Markdown", "md"),
                        (ListFormat::Html, "Web page", "html"),
                        (ListFormat::Txt, "Plain text", "txt"),
                        (ListFormat::Csv, "Spreadsheet (CSV)", "csv"),
                        (ListFormat::Json, "JSON", "json"),
                    ] {
                        if ui.selectable_label(false, name).clicked() {
                            export = Some((f, ext));
                        }
                    }
                });
        });
    });
    let words: Vec<String> = s
        .search
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let shown: Vec<&Row> = o
        .rows
        .iter()
        .filter(|r| s.kind.is_none_or(|k| r.kind == k))
        .filter(|r| s.side.is_none_or(|x| r.side == x))
        .filter(|r| words.iter().all(|w| r.find.contains(w.as_str())))
        .collect();
    let total: u64 = shown.iter().filter_map(|r| r.size).sum();
    w::small(
        ui,
        if shown.len() == o.rows.len() {
            format!("{}, {}", w::n(shown.len(), "file"), size(total))
        } else {
            format!(
                "{} of {}, {}",
                shown.len(),
                w::n(o.rows.len(), "file"),
                size(total)
            )
        },
    );

    let (mut remove, mut clear) = (false, false);
    if !s.picked.is_empty() {
        let n = s.picked.len();
        let busy = app.jobs.iter().any(|j| j.slot == Slot::Prepare);
        w::action_bar(ui, "modpicked", |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                remove = w::primary(ui, &format!("Remove {n}")).clicked();
            });
            clear = w::button(ui, "Clear").clicked();
            w::muted(
                ui,
                "You'll see what depends on them before anything is written.",
            );
        });
    }
    let s = &mut app.view.mods;
    if shown.is_empty() {
        ui.add_space(20.0);
        w::muted(
            ui,
            if o.rows.is_empty() {
                "The pack is empty. Search and add finds mods for it."
            } else {
                "Nothing matches that."
            },
        );
    }
    let images = &mut app.images;
    egui::ScrollArea::vertical()
        .id_salt("modrows")
        .auto_shrink([false, false])
        .show_rows(ui, ROW, shown.len(), |ui, range| {
            for r in &shown[range] {
                let picked = s.picked.contains(&r.index);
                if row(ui, images, r, picked) {
                    if picked {
                        s.picked.remove(&r.index);
                    } else {
                        s.picked.insert(r.index);
                    }
                }
            }
        });
    if clear {
        s.picked.clear();
    }
    if remove {
        propose_remove(app);
    }
    if let Some((f, ext)) = export {
        save_list(app, f, ext);
    }
}

fn plural_kind(k: Kind) -> String {
    let l = packbun_core::cmd::info::capitalize(k.label());
    format!("{l}s")
}

/// One line; a click anywhere on it picks or unpicks. True when clicked.
fn row(ui: &mut Ui, images: &mut crate::images::Images, r: &Row, picked: bool) -> bool {
    let p = pal(ui);
    let width = ui.available_width() - 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    let resp = resp.on_hover_text(&r.file);
    let t = ui.ctx().animate_bool(resp.id, resp.hovered());
    let base = if picked { p.accent_soft } else { p.surface };
    ui.painter()
        .rect_filled(rect, 8.0, base.lerp_to_gamma(p.surface3, t * 0.5));
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8.0,
            egui::Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }
    // Pick box.
    let b =
        egui::Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(16.0, 16.0));
    if picked {
        ui.painter().rect_filled(b, 4.0, p.accent);
        ui.painter().rect_filled(b.shrink(5.0), 1.0, p.on_accent);
    } else {
        ui.painter().rect_stroke(
            b,
            4.0,
            egui::Stroke::new(1.5, p.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    let icon = egui::Rect::from_min_size(
        pos2(rect.left() + 44.0, rect.center().y - 17.0),
        vec2(34.0, 34.0),
    );
    images.paint(ui, icon, r.icon.as_deref(), &r.name);

    let right = rect.right() - 12.0;
    let y = rect.center().y;
    let mut x = right;
    // Page link.
    let mut linked = false;
    if let Some(url) = &r.page {
        let lr = egui::Rect::from_center_size(pos2(right - 22.0, y), vec2(48.0, 28.0));
        let l = ui.interact(lr, resp.id.with("page"), Sense::click());
        let l = l.on_hover_text(url);
        l.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("Page of {}", r.name)));
        let c = if l.hovered() { p.accent } else { p.accent_ink };
        ui.painter().text(
            lr.center(),
            Align2::CENTER_CENTER,
            "Page",
            FontId::proportional(13.5),
            c,
        );
        if l.clicked() {
            files::open_link(url);
            linked = true;
        }
    }
    x -= 60.0;
    ui.painter().text(
        pos2(x, y),
        Align2::RIGHT_CENTER,
        r.size.map(size).unwrap_or_default(),
        FontId::proportional(13.0),
        p.text2,
    );
    x -= 76.0;
    let mut tags: Vec<(&str, egui::Color32)> = Vec::new();
    if r.side != "both" {
        tags.push((
            r.side,
            if r.side == "client" {
                p.accent_ink
            } else {
                p.ok
            },
        ));
    }
    if r.kind != Kind::Mod {
        tags.push((r.kind.label(), p.text2));
    }
    for t in &r.tags {
        tags.push((t, p.warn));
    }
    for (t, c) in tags {
        let g =
            ui.painter()
                .layout_no_wrap(t.to_string(), FontId::new(12.0, crate::fonts::bold()), c);
        let chip = egui::Rect::from_min_size(
            pos2(x - g.size().x - 14.0, y - g.size().y / 2.0 - 3.0),
            g.size() + vec2(14.0, 6.0),
        );
        ui.painter()
            .rect_filled(chip, 5.0, p.surface.lerp_to_gamma(c, 0.14));
        ui.painter().galley(chip.min + vec2(7.0, 3.0), g, c);
        x = chip.left() - 6.0;
    }
    let left = rect.left() + 90.0;
    let clip = egui::Rect::from_min_max(pos2(left, rect.top()), pos2(x - 6.0, rect.bottom()));
    let text = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    text.text(
        pos2(left, y - 9.0),
        Align2::LEFT_CENTER,
        &r.name,
        FontId::new(14.5, crate::fonts::bold()),
        p.text,
    );
    let under = if r.version.is_empty() {
        &r.file
    } else {
        &r.version
    };
    text.text(
        pos2(left, y + 10.0),
        Align2::LEFT_CENTER,
        under,
        FontId::proportional(13.0),
        p.text2,
    );
    resp.widget_info(|| {
        WidgetInfo::selected(
            Role::CheckBox,
            true,
            picked,
            format!("{} {}", r.name, r.version),
        )
    });
    resp.clicked() && !linked
}

fn propose_remove(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    let gone: Vec<usize> = app.view.mods.picked.iter().copied().collect();
    app.spawn(
        Slot::Prepare,
        "Checking what depends on them",
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            let mut lines: Vec<_> = gone
                .iter()
                .map(|&i| {
                    let n = a.name(&pack, i);
                    line(
                        Tone::Remove,
                        format!("{n} ({})", pack.entries[i].file_name()),
                    )
                })
                .collect();
            for i in add::dependents(&pack, &a, &gone) {
                lines.insert(
                    0,
                    line(
                        Tone::Warn,
                        format!("{} needs something you're removing", a.name(&pack, i)),
                    ),
                );
            }
            let mut new = (*pack).clone();
            add::drop_entries(&mut new, &gone);
            Ok((new, lines, gone.len()))
        },
        |app, r| match r {
            Ok(((new, lines, n), _)) => {
                let Some(open) = &app.open else { return };
                let title = format!("Remove {} from {}", w::n(n, "file"), open.pack.name);
                let r = Review::new(open, title, new, lines);
                app.propose(r);
            }
            Err(e) => app.fail("Couldn't work out the change", e),
        },
    );
}

fn save_list(app: &mut App, f: ListFormat, ext: &'static str) {
    let Some(open) = app.open.clone() else { return };
    let name = packbun_core::pack::safe_file_name(&format!("{} mod list.{ext}", open.pack.name));
    app.ask(
        files::Ask::Save(name, "Mod list", ext),
        None,
        move |app, v| {
            let Some(out) = v.into_iter().next() else {
                return;
            };
            let target = out.clone();
            app.spawn(
                Slot::Write,
                "Writing the mod list",
                move |ctx| {
                    let (pack, a) = looked_up(ctx, &open);
                    let text = modlist::render(&pack, &modlist::rows(&pack, &a), f)?;
                    packbun_core::net::write_atomic(&target, text.as_bytes())
                },
                move |app, r| match r {
                    Ok(_) => app.toast_wrote(&out),
                    Err(e) => app.write_failed("Couldn't write the list", e),
                },
            );
        },
    );
}
