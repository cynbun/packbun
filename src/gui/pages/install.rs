//! Download everything into a playable folder.

use super::server::beside;
use super::tidy;
use crate::app::{App, Open};
use crate::jobs::Slot;
use crate::review::{OutKind, OutPath, wrote_row};
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::brand::NAME;
use packbun_core::cmd::install::{prepare_side, write_install};
use packbun_core::model::OverrideSide;
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    done: Option<(PathBuf, bool, Vec<String>)>,
}

struct Form {
    prism: bool,
    server: bool,
    out: OutPath,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(
        ui,
        "Install",
        "Downloads every file, checks its hash and lays it out as a game folder. The pack you have open isn't touched.",
    );
    let busy = app.busy(Slot::Write);
    let s = &mut app.view.install;
    let mut f = s.form.take().unwrap_or_else(|| Form {
        prism: true,
        server: false,
        out: OutPath::new(beside(&o, "-instance", ""), OutKind::Folder),
    });
    let mut browse = None;
    let mut go = false;
    w::scroll(ui, "install", |ui| {
        w::card(ui, |ui| {
            ui.radio_value(&mut f.prism, true, "A Prism Launcher instance");
            ui.radio_value(&mut f.prism, false, "A plain game folder for any launcher");
            ui.checkbox(&mut f.server, "Server files instead of client files");
            ui.add_space(4.0);
            ui.label("Install into");
            let ok = if busy {
                w::muted(ui, "Writing. Progress is in the sidebar.");
                false
            } else {
                let mut keep = vec![o.path.as_path()];
                keep.extend(o.original.as_deref());
                let (ok, b) = f.out.ui(ui, &keep);
                browse = b;
                ok
            };
            let bytes: u64 = o.pack.entries.iter().filter_map(|e| e.size).sum();
            w::small(
                ui,
                format!(
                    "About {} on disk. Files {NAME} downloaded before come from its cache.",
                    packbun_core::report::size(bytes)
                ),
            );
            ui.add_enabled_ui(ok && !busy, |ui| {
                go = w::primary(ui, "Install").clicked();
            });
        });
        if let Some((path, prism, notes)) = &s.done {
            w::section(ui, "Done");
            w::card(ui, |ui| {
                wrote_row(ui, path);
                w::muted(
                    ui,
                    if *prism {
                        "Move the folder into Prism's instances folder and it shows up there."
                            .to_string()
                    } else {
                        format!(
                            "Point a launcher profile at this folder and pick {} for Minecraft {}.",
                            o.pack.loader, o.pack.minecraft
                        )
                    },
                );
                w::notes(ui, notes);
            });
        }
    });
    if go {
        start(app, &o, &f);
    }
    app.view.install.form = Some(f);
    if let Some(b) = browse {
        app.browse(b);
    }
}

fn start(app: &mut App, o: &Open, f: &Form) {
    let mut pack = (*o.pack).clone();
    let out = f.out.path();
    let target = out.clone();
    let prism = f.prism;
    let side = if f.server {
        OverrideSide::Server
    } else {
        OverrideSide::Client
    };
    let from = o.path.clone();
    app.view.install.done = None;
    app.spawn(
        Slot::Write,
        format!("Installing {}", pack.name),
        move |ctx| {
            prepare_side(ctx, &mut pack, side);
            write_install(ctx, &pack, &target, side, prism)
        },
        move |app, r| match r {
            Ok((mut notes, more)) => {
                if app.page != crate::nav::Page::Install {
                    app.toast_wrote(&out);
                }
                notes.extend(more);
                if app.open.as_ref().is_some_and(|o| o.path == from) {
                    app.view.install.form = None;
                    app.view.install.done = Some((out, prism, tidy(notes)));
                }
            }
            Err(e) => app.write_failed("Couldn't install the pack", e),
        },
    );
}
