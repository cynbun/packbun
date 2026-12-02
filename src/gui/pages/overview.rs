//! The pack at a glance.

use super::{load_versions, tidy, version_picker};
use crate::app::{App, LOADERS, platform_text};
use crate::files;
use crate::jobs::Slot;
use crate::nav::Page;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Frame, Margin, Stroke, Ui, vec2};
use packbun_core::brand::NAME;
use packbun_core::model::{Kind, Loader};
use packbun_core::report::size;

#[derive(Default)]
pub struct State {
    /// Being edited: Minecraft version and loader.
    platform: Option<(String, Loader, String)>,
}

fn tile(ui: &mut Ui, number: &str, label: &str) {
    let p = pal(ui);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(118.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(w::bold(number, 22.0));
                w::small(ui, label);
            });
        });
}

/// Opens the box for Minecraft and loader version.
pub fn edit_platform(app: &mut App) {
    if let Some(o) = &app.open {
        app.view.overview.platform = Some((
            o.pack.minecraft.clone(),
            o.pack.loader,
            o.pack.loader_version.clone(),
        ));
    }
}

/// A step people usually take next.
fn step(ui: &mut Ui, title: &str, text: &str, button: &str) -> bool {
    let mut hit = false;
    w::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 190.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(w::bold(title, 15.0));
                w::muted(ui, text);
            });
            w::right(ui, |ui| hit = w::button(ui, button).clicked());
        });
    });
    hit
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    let pack = &o.pack;
    let p = pal(ui);
    w::scroll(ui, "overview", |ui| {
        ui.horizontal(|ui| {
            ui.heading(&pack.name);
            if !pack.version.is_empty() && !pack.name.ends_with(&pack.version) {
                ui.label(egui::RichText::new(&pack.version).size(18.0).color(p.text2));
            }
            if o.original.is_some() {
                w::chip(ui, "Working copy", p.accent_ink);
            }
        });
        w::text_row(ui, |ui| {
            ui.label(platform_text(ui, pack));
            w::muted(ui, format!("· {}", pack.format));
            if !pack.author.is_empty() {
                w::muted(ui, format!("· by {}", pack.author));
            }
        });
        if !pack.summary.is_empty() {
            w::muted(ui, packbun_core::report::clip(&pack.summary, 300));
        }
        w::text_row(ui, |ui| {
            let full = o.path.display().to_string();
            w::small(ui, w::short_path(&o.path, 90)).on_hover_text(full);
            if w::quiet(ui, "Show in folder").clicked() {
                files::show_in_folder(&o.path);
            }
        });
        if let Some(orig) = &o.original {
            w::small(ui, format!("Copied from {}", orig.display()));
        }
        ui.add_space(6.0);

        let unknown = pack.minecraft.is_empty()
            || (pack.loader == Loader::Vanilla && pack.count(Kind::Mod) > 0);
        if unknown || app.view.overview.platform.is_some() {
            platform_card(app, ui, unknown);
        }

        let sizes: u64 = pack.entries.iter().filter_map(|e| e.size).sum();
        let configs: u64 = pack.overrides.iter().map(|o| o.bytes.len() as u64).sum();
        let mut tiles: Vec<(String, String)> = Vec::new();
        for k in [
            Kind::Mod,
            Kind::ResourcePack,
            Kind::ShaderPack,
            Kind::DataPack,
        ] {
            let n = pack.count(k);
            if n > 0 || k == Kind::Mod {
                let s = if n == 1 { "" } else { "s" };
                tiles.push((n.to_string(), format!("{}{s}", k.label())));
            }
        }
        tiles.push((
            pack.overrides.len().to_string(),
            format!("config files, {}", size(configs)),
        ));
        if sizes > 0 {
            tiles.push((size(sizes), "mods and packs".into()));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for (n, l) in &tiles {
                tile(ui, n, l);
            }
        });
        let count = |f: fn(&packbun_core::model::Entry) -> bool| {
            pack.entries.iter().filter(|e| f(e)).count()
        };
        let bundled = count(|e| e.bytes.is_some());
        let disabled = count(|e| e.is_disabled());
        let client = o.rows.iter().filter(|r| r.side == "client").count();
        let mut facts = Vec::new();
        if client > 0 {
            facts.push(format!("{client} client-only"));
        }
        if bundled > 0 {
            facts.push(format!(
                "{bundled} carried inside the pack instead of downloaded"
            ));
        }
        if disabled > 0 {
            facts.push(format!("{disabled} disabled"));
        }
        if !facts.is_empty() {
            w::small(ui, facts.join(" · "));
        }
        if !unknown && app.view.overview.platform.is_none() {
            w::text_row(ui, |ui| {
                w::small(
                    ui,
                    "Want to see how it looks for another version or loader?",
                );
                if w::quiet(ui, "Treat it as...").clicked() {
                    app.view.overview.platform = Some((
                        pack.minecraft.clone(),
                        pack.loader,
                        pack.loader_version.clone(),
                    ));
                }
            });
        }

        w::section(ui, "What next");
        if step(
            ui,
            "Check for problems",
            "Missing dependencies, mods that break each other, duplicates, wrong loader or version. Downloads the jars once to read them.",
            "Check",
        ) {
            app.page = Page::Problems;
            if app.view.check.done().is_none() && !app.busy(Slot::Check) {
                super::problems::start(app);
            }
        }
        if step(
            ui,
            "Look for updates",
            "Newer versions for this loader and Minecraft version. You pick which ones.",
            "See updates",
        ) {
            app.page = Page::Updates;
            if app.view.updates.done().is_none() && !app.busy(Slot::Updates) {
                super::updates::start(app);
            }
        }
        if o.path.is_dir()
            && step(
                ui,
                "Read its logs",
                "Finds the last crash report or log of this instance and points at the likely mods.",
                "Read logs",
            )
            && let Some(g) = super::crash::open_game(app)
        {
            super::crash::open_instance(app, g);
        }
        if step(
            ui,
            "Get suggestions",
            "Performance mods, add-ons and fixes for what you have, shaders and resource packs.",
            "Suggest",
        ) {
            app.page = Page::Suggestions;
            if app.view.suggest.done().is_none() && !app.busy(Slot::Suggest) {
                super::suggestions::start(app);
            }
        }
        if !o.notes.is_empty() {
            w::section(ui, "Good to know");
            for n in tidy(o.notes.to_vec()) {
                w::muted(ui, n);
            }
        }
        if o.analysis.is_none() && !app.busy(Slot::Names) {
            ui.horizontal(|ui| {
                w::muted(ui, "Names, versions and icons weren't looked up.");
                if w::button(ui, "Look them up").clicked() {
                    app.look_up();
                }
            });
        }
    });
}

/// Prepares a pack that only differs in what it runs on.
fn write_platform(app: &mut App, to: &(String, Loader, String)) {
    let Some(o) = app.open.clone() else { return };
    let (mc, loader, version) = (to.0.trim().to_string(), to.1, to.2.trim().to_string());
    app.spawn(
        Slot::Prepare,
        "Preparing the change",
        move |ctx| {
            let mut new = (*o.pack).clone();
            new.loader_version = if version.is_empty() {
                match loader {
                    Loader::Forge | Loader::NeoForge => anyhow::bail!(
                        "{loader} needs its version number. It's on the loader's website."
                    ),
                    _ => packbun_core::cmd::latest_loader_version(ctx, loader, &mc)?,
                }
            } else {
                version
            };
            new.minecraft = mc;
            new.loader = loader;
            Ok(new)
        },
        |app, r| match r {
            Ok((new, _)) => {
                let Some(open) = &app.open else { return };
                if new.platform() == open.platform {
                    app.toast("The pack already says that");
                    return;
                }
                let title = format!("Change what {} runs on", open.pack.name);
                let r = crate::review::Review::new(open, title, new, vec![]);
                app.propose(r);
            }
            Err(e) => app.fail("Couldn't prepare the change", e),
        },
    );
}

fn platform_card(app: &mut App, ui: &mut Ui, unknown: bool) {
    load_versions(app);
    let Some(o) = &app.open else { return };
    let now = (
        o.pack.minecraft.clone(),
        o.pack.loader,
        o.pack.loader_version.clone(),
    );
    let mut edit = app.view.overview.platform.clone().unwrap_or(now);
    let (mut apply, mut cancel, mut write) = (false, false, false);
    let border = if unknown {
        pal(ui).warn
    } else {
        pal(ui).border
    };
    w::card_in(ui, border, |ui| {
        ui.label(w::bold(
            if unknown {
                "What does this pack run on?"
            } else {
                "Treat the pack as"
            },
            15.0,
        ));
        w::muted(
            ui,
            if unknown {
                "It doesn't say. Checks, updates and suggestions need to know."
            } else {
                "Checks, updates and suggestions then use this. \"Write it to the pack\" puts it into a copy of the pack file."
            },
        );
        ui.horizontal(|ui| {
            version_picker(ui, "treat", &mut edit.0, &app.tools.versions);
            for l in LOADERS {
                if ui.selectable_value(&mut edit.1, l, l.to_string()).changed() {
                    edit.2.clear();
                }
            }
        });
        if edit.1 != Loader::Vanilla {
            ui.horizontal(|ui| {
                ui.label(format!("{} version", edit.1));
                let hint = if matches!(edit.1, Loader::Forge | Loader::NeoForge) {
                    "from the loader's website"
                } else {
                    "newest"
                };
                ui.add(
                    egui::TextEdit::singleline(&mut edit.2)
                        .hint_text(hint)
                        .desired_width(200.0)
                        .margin(Margin::symmetric(10, 8)),
                );
            });
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!edit.0.trim().is_empty(), |ui| {
                apply = w::primary(ui, "Use this").clicked();
            });
            let folder = app
                .open
                .as_ref()
                .is_some_and(|o| o.pack.format == packbun_core::model::Format::Folder);
            // An instance's loader is the launcher's business.
            ui.add_enabled_ui(!folder && !edit.0.trim().is_empty(), |ui| {
                write = w::button(ui, "Write it to the pack")
                    .on_disabled_hover_text("Change an instance's loader in its launcher.")
                    .clicked();
            });
            if !unknown {
                cancel = w::button(ui, "Cancel").clicked();
            }
        });
    });
    ui.add_space(4.0);
    if write {
        write_platform(app, &edit);
        app.view.overview.platform = Some(edit);
    } else if apply {
        app.set_platform(&edit.0, edit.1, &edit.2);
        app.toast(format!(
            "{NAME} now treats the pack as {} {}",
            edit.1,
            edit.0.trim()
        ));
    } else if cancel {
        app.view.overview.platform = None;
    } else {
        app.view.overview.platform = Some(edit);
    }
}
