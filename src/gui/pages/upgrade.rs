//! Which mods are ready for another Minecraft version or loader.

use super::{load_versions, tidy, version_picker};
use crate::app::{App, LOADERS, Load, looked_up};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, RichText, Sense, Ui, vec2};
use packbun_core::cmd::updates::{Readiness, readiness};
use packbun_core::model::Loader;

#[derive(Default)]
pub struct State {
    to: String,
    loader: Option<Loader>,
    found: Load<Found>,
    show_ready: bool,
}

pub struct Found {
    to: String,
    loader: Loader,
    rows: Vec<Readiness>,
    notes: Vec<String>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    load_versions(app);
    w::title(
        ui,
        "Minecraft upgrade",
        "Which of your mods already have a version for another Minecraft version or loader. Nothing is changed.",
    );
    let busy = app.busy(Slot::Upgrade);
    let s = &mut app.view.upgrade;
    if s.to.is_empty() && !app.tools.versions.is_empty() {
        s.to = app.tools.versions[0].clone();
    }
    let mut loader = s.loader.unwrap_or(o.pack.loader);
    let mut go = false;
    w::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("Move to");
            version_picker(ui, "upgradeto", &mut s.to, &app.tools.versions);
            egui::ComboBox::from_id_salt("upgradeloader")
                .selected_text(loader.to_string())
                .show_ui(ui, |ui| {
                    for l in LOADERS.into_iter().filter(|l| *l != Loader::Vanilla) {
                        ui.selectable_value(&mut loader, l, l.to_string());
                    }
                });
            ui.add_enabled_ui(!busy && !s.to.trim().is_empty(), |ui| {
                go = w::primary(ui, "Check").clicked();
            });
        });
        if busy {
            w::muted(ui, "Working on it. Progress is in the sidebar.");
        }
    });
    s.loader = Some(loader);
    ui.add_space(6.0);
    w::scroll(ui, "upgrade", |ui| match &s.found {
        Load::Not => {}
        Load::Failed(e) => w::failed(ui, "That didn't work", e),
        Load::Done(f) => {
            let p = pal(ui);
            let of = |r: Option<bool>| f.rows.iter().filter(move |x| x.ready == r);
            let ready = of(Some(true)).count();
            let total = f.rows.len();
            ui.label(w::bold(
                format!(
                    "{ready} of {} {} ready for {} {}",
                    w::n(total, "mod"),
                    if ready == 1 { "is" } else { "are" },
                    f.loader,
                    f.to
                ),
                17.0,
            ));
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
            let step = 12.0;
            let cells = (rect.width() / step).floor().max(1.0) as usize;
            for i in 0..cells {
                let c = if total > 0 && i * total < ready * cells {
                    p.ok
                } else {
                    p.surface3
                };
                let r = egui::Rect::from_min_size(
                    rect.min + vec2(i as f32 * step, 0.0),
                    vec2(step - 3.0, 10.0),
                );
                ui.painter().rect_filled(r, 0.0, c);
            }
            ui.add_space(4.0);
            let mut list = |ui: &mut Ui, title: &str, which: Option<bool>, c| {
                let rows: Vec<&Readiness> = of(which).collect();
                if rows.is_empty() {
                    return;
                }
                w::section(ui, &format!("{title} ({})", rows.len()));
                w::card(ui, |ui| {
                    for r in rows {
                        ui.horizontal(|ui| {
                            let icon = o.analysis.as_ref().and_then(|a| a.icon(r.index));
                            app.images.icon(ui, 24.0, icon.as_deref(), &r.name);
                            ui.label(&r.name);
                            if r.library {
                                w::chip(ui, "library", p.text2);
                            }
                            if let Some(v) = &r.version {
                                ui.label(RichText::new(v).color(c));
                            }
                        });
                    }
                });
            };
            list(ui, "Not there yet", Some(false), p.warn);
            list(
                ui,
                if super::curseforge_key() {
                    "Not found on Modrinth or CurseForge"
                } else {
                    "Not on Modrinth (CurseForge needs a key)"
                },
                None,
                p.text2,
            );
            if ready > 0 {
                ui.add_space(6.0);
                ui.checkbox(
                    &mut s.show_ready,
                    format!("Show the {ready} that are ready"),
                );
                if s.show_ready {
                    list(ui, "Ready", Some(true), p.text2);
                }
            }
            w::notes(ui, &f.notes);
        }
    });
    if go {
        start(app);
    }
}

fn start(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    if app.store.offline {
        app.fail(
            "Offline mode is on",
            "This asks Modrinth what exists. Turn offline mode off in Settings.",
        );
        return;
    }
    let to = app.view.upgrade.to.trim().to_string();
    let loader = app.view.upgrade.loader.unwrap_or(open.pack.loader);
    app.spawn(
        Slot::Upgrade,
        format!("Checking for {to}"),
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            ctx.net.monitor.hint("asking what exists");
            let rows = readiness(ctx, &pack, &a, &to, loader);
            ctx.net.check_cancel()?;
            Ok((to, loader, rows))
        },
        |app, r| {
            app.view.upgrade.found = match r {
                Ok(((to, loader, rows), notes)) => Load::Done(Found {
                    to,
                    loader,
                    rows,
                    notes: tidy(notes),
                }),
                Err(e) => Load::Failed(e),
            }
        },
    );
}
