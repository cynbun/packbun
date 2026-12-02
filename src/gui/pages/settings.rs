//! Looks, offline mode, the CurseForge key, the cache, about.

use super::curseforge_key;
use crate::app::App;
use crate::files;
use crate::images::Images;
use crate::jobs::Slot;
use crate::store::Look;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::brand;
use packbun_core::net::{cache_root, cache_usage, clear_cache};
use packbun_core::report::size;

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(ui, "Settings", "");
    if app.tools.cache.is_none() && !app.busy(Slot::Cache) {
        measure(app);
    }
    w::scroll(ui, "settings", |ui| {
        w::card(ui, |ui| {
            ui.label(w::bold("Look", 15.0));
            ui.horizontal(|ui| {
                let mut look = app.store.look;
                ui.radio_value(&mut look, Look::System, "Same as the system");
                ui.radio_value(&mut look, Look::Light, "Light");
                ui.radio_value(&mut look, Look::Dark, "Dark");
                if look != app.store.look {
                    app.store.look = look;
                    app.apply_look(ui.ctx());
                }
            });
        });
        w::card(ui, |ui| {
            ui.label(w::bold("Network", 15.0));
            if ui
                .checkbox(
                    &mut app.store.offline,
                    "Offline mode: use only what's in the cache",
                )
                .changed()
            {
                app.images = Images::new(ui.ctx(), app.store.offline);
            }
            w::small(
                ui,
                format!(
                    "{} talks to Modrinth, CurseForge (with a key), their download servers, the loader websites, and mclo.gs when you paste its links. Nothing else, and nothing about you.",
                    brand::NAME
                ),
            );
        });
        w::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(w::bold("CurseForge key", 15.0));
                let p = pal(ui);
                if curseforge_key() {
                    w::chip(ui, "Set", p.ok);
                } else {
                    w::chip(ui, "Not set", p.warn);
                }
            });
            if curseforge_key() {
                w::muted(
                    ui,
                    "Taken from the CURSEFORGE_API_KEY environment variable. It's only sent to api.curseforge.com and never saved.",
                );
            } else {
                w::muted(
                    ui,
                    "Modrinth needs no key, CurseForge does. Without one you can still open, check and convert Modrinth packs and folders. Reading what's in a CurseForge .zip, CurseForge updates, search and matching files on CurseForge are skipped.",
                );
                w::muted(
                    ui,
                    format!(
                        "Make a free key at console.curseforge.com, put it in the environment variable CURSEFORGE_API_KEY, and start {} again. It isn't saved by {}.",
                        brand::NAME,
                        brand::NAME
                    ),
                );
                ui.horizontal(|ui| {
                    if w::button(ui, "Open the CurseForge console").clicked() {
                        files::open_link("https://console.curseforge.com/");
                    }
                    if cfg!(windows)
                        && w::button(ui, "Copy the PowerShell command").clicked()
                    {
                        ui.ctx().copy_text(
                            "[Environment]::SetEnvironmentVariable('CURSEFORGE_API_KEY', 'your-key', 'User')".into(),
                        );
                    }
                });
            }
        });
        w::card(ui, |ui| {
            ui.label(w::bold("Cache", 15.0));
            let dir = cache_root();
            match (&dir, app.tools.cache) {
                (Some(_), Some((n, bytes))) => {
                    w::muted(ui, format!("{}, {}", w::n(n as usize, "file"), size(bytes)))
                }
                (Some(_), None) => w::muted(ui, "Measuring."),
                (None, _) => w::muted(ui, "There's no cache folder on this system."),
            };
            if let Some(d) = dir {
                w::small(ui, d.display().to_string());
                ui.horizontal(|ui| {
                    let free = app.jobs.is_empty();
                    ui.add_enabled_ui(free, |ui| {
                        let sure = app.tools.clear_asked;
                        let hit = if sure {
                            w::danger(ui, "Really clear it")
                        } else {
                            w::button(ui, "Clear the cache")
                        };
                        if hit
                            .on_hover_text("Downloaded jars and answers from Modrinth. They're fetched again when needed.")
                            .clicked()
                        {
                            if sure {
                                clear(app, d.clone());
                            }
                            app.tools.clear_asked = !sure;
                        }
                    });
                    if w::button(ui, "Show in folder").clicked() {
                        files::show_in_folder(&d);
                    }
                });
            }
        });
        w::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    eframe::egui::Image::new(&app.logo)
                        .fit_to_exact_size(eframe::egui::vec2(60.0, 60.0)),
                );
                ui.vertical(|ui| {
                    ui.label(w::bold(format!("{} {}", brand::NAME, brand::VERSION), 15.0));
                    w::muted(
                        ui,
                        format!(
                            "In a terminal it's called {}. Try {} --help.",
                            brand::BIN,
                            brand::BIN
                        ),
                    );
                });
            });
        });
    });
}

fn measure(app: &mut App) {
    let Some(d) = cache_root() else { return };
    app.spawn(
        Slot::Cache,
        "Measuring the cache",
        move |_| Ok(cache_usage(&d)),
        |app, r| {
            if let Ok((v, _)) = r {
                app.tools.cache = Some(v);
            }
        },
    );
}

fn clear(app: &mut App, d: std::path::PathBuf) {
    app.spawn(
        Slot::Cache,
        "Clearing the cache",
        move |_| clear_cache(&d),
        |app, r| {
            app.tools.cache = None;
            match r {
                Ok(_) => app.toast("Cache cleared"),
                Err(e) => app.fail("Couldn't clear all of the cache", e),
            }
        },
    );
}
