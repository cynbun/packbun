//! Packs that launchers have installed on this computer.

use crate::app::{App, Load};
use crate::files::{self, Ask};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{RichText, Ui};
use packbun_core::launchers::{Instance, find};
use packbun_core::report::ago;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Default)]
pub struct State {
    pub found: Load<Vec<Instance>>,
    search: String,
}

/// Looks once; the page and the crash reader both use the list.
pub fn load(app: &mut App) {
    if matches!(app.tools.installed.found, Load::Not) && !app.busy(Slot::Instances) {
        refresh(app);
    }
}

pub fn refresh(app: &mut App) {
    let extra = app.store.instance_dirs.clone();
    app.spawn(
        Slot::Instances,
        "Finding installed packs",
        move |_| Ok(find(&extra)),
        |app, r| app.tools.installed.found.set(r),
    );
}

pub fn ago_text(t: u64) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ago(now.saturating_sub(t))
}

pub fn show(app: &mut App, ui: &mut Ui) {
    load(app);
    w::title(
        ui,
        "Installed packs",
        "From the Modrinth App, Prism, PolyMC, MultiMC, CurseForge, ATLauncher, GDLauncher, the FTB App, Technic and the Minecraft Launcher.",
    );
    let busy = app.busy(Slot::Instances);
    let mut again = false;
    let mut pick = false;
    ui.horizontal(|ui| {
        w::search_field(
            ui,
            "instsearch",
            &mut app.tools.installed.search,
            "Search name or launcher",
            240.0,
        );
        ui.add_enabled_ui(!busy, |ui| again = w::button(ui, "Look again").clicked());
        pick = w::button(ui, "Look in another folder")
            .on_hover_text("An instance, or a folder with instances in it, for portable launchers and moved folders.")
            .clicked();
    });
    ui.add_space(4.0);
    let (mut open, mut logs, mut forget) = (None, None, None);
    w::scroll(ui, "installed", |ui| {
        let p = pal(ui);
        match &app.tools.installed.found {
            Load::Not => {
                w::muted(ui, "Looking.");
            }
            Load::Failed(e) => w::failed(ui, "Couldn't look for packs", e),
            Load::Done(list) => {
                let q = app.tools.installed.search.to_lowercase();
                let mut any = false;
                for i in list {
                    if !format!("{} {}", i.name, i.launcher)
                        .to_lowercase()
                        .contains(q.trim())
                    {
                        continue;
                    }
                    any = true;
                    w::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            app.images.icon(ui, 40.0, None, &i.name);
                            ui.vertical(|ui| {
                                ui.set_max_width(ui.available_width() - 270.0);
                                ui.spacing_mut().item_spacing.y = 3.0;
                                w::text_row(ui, |ui| {
                                    ui.label(w::bold(&i.name, 15.0));
                                    w::chip(ui, &i.launcher, p.accent_ink);
                                });
                                let mut facts = Vec::new();
                                match (&i.loader, &i.minecraft) {
                                    (Some(l), Some(m)) => facts.push(format!("{l} {m}")),
                                    (None, Some(m)) => facts.push(m.clone()),
                                    (Some(l), None) => facts.push(l.to_string()),
                                    _ => {}
                                }
                                facts.push(w::n(i.mods, "mod"));
                                facts.push(match i.last_played {
                                    Some(t) => format!("last log {}", ago_text(t)),
                                    None => "no logs yet".into(),
                                });
                                ui.label(RichText::new(facts.join(" · ")).color(p.text2));
                                w::small(ui, w::short_path(&i.dir, 64))
                                    .on_hover_text(i.dir.display().to_string());
                            });
                            w::right(ui, |ui| {
                                if w::primary(ui, "Open").clicked() {
                                    open = Some(i.dir.clone());
                                }
                                ui.add_enabled_ui(i.last_played.is_some(), |ui| {
                                    if w::button(ui, "Logs").clicked() {
                                        logs = Some(i.game.clone());
                                    }
                                });
                                if w::quiet(ui, "Folder").clicked() {
                                    files::show_in_folder(&i.game);
                                }
                            });
                        });
                    });
                }
                if !any {
                    w::muted(
                        ui,
                        if list.is_empty() {
                            "None found in the usual places. If your launcher keeps its instances somewhere else, point me to that folder."
                        } else {
                            "Nothing matches that."
                        },
                    );
                }
            }
        }
        if !app.store.instance_dirs.is_empty() {
            w::section(ui, "Also looking in");
            for (n, d) in app.store.instance_dirs.iter().enumerate() {
                w::text_row(ui, |ui| {
                    w::muted(ui, d.display().to_string());
                    if w::quiet(ui, "Stop looking there").clicked() {
                        forget = Some(n);
                    }
                });
            }
        }
    });
    if let Some(n) = forget {
        app.store.instance_dirs.remove(n);
        again = true;
    }
    if again {
        refresh(app);
    }
    if pick {
        app.ask(Ask::Folder, None, add_folder);
    }
    if let Some(d) = open {
        app.open_pack(d, None);
    }
    if let Some(g) = logs {
        super::crash::open_instance(app, g);
    }
}

fn add_folder(app: &mut App, v: Vec<PathBuf>) {
    let Some(p) = v.into_iter().next() else {
        return;
    };
    let mut extra = app.store.instance_dirs.clone();
    if !extra.contains(&p) {
        extra.push(p.clone());
    }
    app.spawn(
        Slot::Instances,
        "Looking in the folder",
        move |_| Ok((find(&extra), find(&[]).len(), extra)),
        move |app, r| match r {
            Ok(((list, usual, extra), _)) => {
                let here = list.iter().filter(|i| i.dir.starts_with(&p)).count();
                if list.len() <= usual && here == 0 {
                    app.fail(
                        "No packs in there",
                        format!("{} has no instances in it that I recognise. Pick the instance's own folder, the one with mods/ in it, or the launcher's instances folder.", p.display()),
                    );
                    return;
                }
                app.store.instance_dirs = extra;
                app.tools.installed.found = Load::Done(list);
                app.toast(format!("{} in that folder", w::n(here, "pack")));
            }
            Err(e) => app.toast_bad(e),
        },
    );
}
