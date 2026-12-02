//! Server pack: what a server needs, start scripts and the loader.

use super::tidy;
use crate::app::{App, Open, looked_up};
use crate::files::unused;
use crate::jobs::Slot;
use crate::review::{OutKind, OutPath, wrote_row};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Ui};
use packbun_core::analyze::Analysis;
use packbun_core::cmd::install::{ServerReport, build_server, server_side};
use packbun_core::cmd::optimize::{java_for, memory_for};
use packbun_core::launch::{Gc, best_gc, server};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    /// Mods that stay and names left out, for the analysis they were made from.
    split: Option<(Arc<Analysis>, usize, Vec<String>)>,
    done: Option<(PathBuf, ServerReport, Vec<String>)>,
}

struct Form {
    zip: bool,
    out: OutPath,
    loader: bool,
    memory: u32,
    /// None: whatever suits the memory.
    gc: Option<Gc>,
}

/// A path next to the pack (or next to its folder).
pub fn beside(o: &Open, suffix: &str, ext: &str) -> PathBuf {
    let name = if o.path.is_dir() {
        o.path.file_name()
    } else {
        o.path.file_stem()
    }
    .map(|s| s.to_string_lossy().into_owned())
    .unwrap_or_else(|| "pack".into());
    unused(o.path.with_file_name(format!("{name}{suffix}{ext}")))
}

impl Form {
    fn out(o: &Open, zip: bool) -> OutPath {
        if zip {
            OutPath::new(beside(o, "-server", ".zip"), OutKind::File(&["zip"]))
        } else {
            OutPath::new(beside(o, "-server", ""), OutKind::Folder)
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(
        ui,
        "Server pack",
        "Only what a server needs, with start scripts. The pack you have open isn't touched.",
    );
    let busy = app.busy(Slot::Write);
    let s = &mut app.view.server;
    if let Some(a) = &o.analysis
        && s.split.as_ref().is_none_or(|(x, ..)| !Arc::ptr_eq(x, a))
    {
        let (server, left) = server_side(&o.pack, a);
        s.split = Some((a.clone(), server.mods().count(), left));
    }
    let stay = s.split.as_ref().map(|x| x.1);
    let mut f = s.form.take().unwrap_or_else(|| Form {
        zip: false,
        out: Form::out(&o, false),
        loader: true,
        memory: memory_for(stay.unwrap_or(o.pack.mods().count()), false),
        gc: None,
    });
    let mut browse = None;
    let mut go = false;
    w::scroll(ui, "server", |ui| {
        w::card(ui, |ui| {
            let before = f.zip;
            ui.horizontal(|ui| {
                ui.radio_value(&mut f.zip, false, "A folder");
                ui.radio_value(&mut f.zip, true, "A .zip file");
            });
            if f.zip != before {
                f.out = Form::out(&o, f.zip);
            }
            ui.horizontal(|ui| {
                ui.label("Memory for the start scripts");
                ui.add(
                    egui::DragValue::new(&mut f.memory)
                        .range(1..=64)
                        .suffix(" GB"),
                );
            });
            ui.checkbox(
                &mut f.loader,
                "Include the mod loader (downloaded from its website)",
            );
            ui.add_space(4.0);
            ui.label("Write to");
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
            ui.add_enabled_ui(ok && !busy, |ui| {
                go = w::primary(ui, "Build server pack").clicked();
            });
            w::small(
                ui,
                "You have to accept the Minecraft EULA yourself before the first start: set eula=true in eula.txt. README-server.txt in the pack has the details.",
            );
        });
        if let Some((path, r, notes)) = &s.done {
            w::section(ui, "Done");
            w::card(ui, |ui| {
                wrote_row(ui, path);
                ui.label(format!(
                    "{} and {}, Java {}, {} GB in the start scripts",
                    w::n(r.mods, "mod"),
                    w::n(r.configs, "config file"),
                    r.java,
                    r.memory
                ));
                if let Some(e) = &r.loader_error {
                    let c = pal(ui).warn;
                    w::copyable(
                        ui,
                        format!(
                            "The loader couldn't be included: {e}. README-server.txt says how to add it."
                        ),
                        c,
                    );
                }
                w::notes(ui, notes);
            });
        }
        start_settings(ui, &o, &mut f);
        if let Some((_, mods, left)) = &s.split {
            w::section(ui, &format!("{} go to the server", w::n(*mods, "mod")));
            if !left.is_empty() {
                w::card(ui, |ui| {
                    ui.label(w::bold(
                        format!("{} client-only, left out", left.len()),
                        14.5,
                    ));
                    w::small(ui, left.join(", "));
                });
            }
        }
    });
    if go {
        start(app, &o, &f);
    }
    app.view.server.form = Some(f);
    if let Some(b) = browse {
        app.browse(b);
    }
}

/// Java settings for this pack's server, and what to do with them.
fn start_settings(ui: &mut Ui, o: &Open, f: &mut Form) {
    w::section(ui, "Best start settings");
    let java = java_for(&o.pack.minecraft);
    let mut gc = f.gc.unwrap_or_else(|| best_gc(java, f.memory));
    w::card(ui, |ui| {
        w::muted(
            ui,
            format!(
                "For {}. The server pack above uses these; they also work for a server you already have.",
                o.pack.platform()
            ),
        );
        ui.horizontal(|ui| {
            ui.label("Memory");
            ui.add(
                egui::DragValue::new(&mut f.memory)
                    .range(1..=64)
                    .suffix(" GB"),
            );
            ui.add_space(12.0);
            if java >= 21 {
                let a = ui.radio_value(&mut gc, Gc::G1, "G1, fits nearly every server");
                let b = ui.radio_value(&mut gc, Gc::Zgc, "ZGC, for 16 GB and spare cores");
                if a.changed() || b.changed() {
                    f.gc = Some(gc);
                }
            }
        });
        let l = server(&o.pack, f.memory, gc);
        let mono = |ui: &mut Ui, text: &str| {
            egui::Frame::new()
                .fill(pal(ui).surface2)
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
        };
        ui.label(w::bold(
            match l.args_file {
                Some(file) => format!("Put this into {file}"),
                None => "Start command".to_string(),
            },
            14.5,
        ));
        let main = if l.args_file.is_some() {
            l.args()
        } else {
            l.command.clone()
        };
        mono(ui, &main);
        if l.args_file.is_some() {
            w::muted(ui, format!("Then start with {}.", l.command));
        }
        ui.horizontal(|ui| {
            let what = if l.args_file.is_some() {
                "Copy the arguments"
            } else {
                "Copy the command"
            };
            if w::primary(ui, what).clicked() {
                ui.ctx().copy_text(main.clone());
            }
            if w::button(ui, "Copy only the flags")
                .on_hover_text("Without the memory, for hosting panels that set it themselves.")
                .clicked()
            {
                ui.ctx().copy_text(l.flags.clone());
            }
        });
        for (title, list) in [("How to use them", &l.how), ("Why these", &l.why)] {
            ui.add_space(4.0);
            ui.label(w::bold(title, 15.0));
            for x in list {
                ui.label(w::bold(&x.title, 14.0));
                w::muted(ui, &x.text);
            }
        }
    });
}

fn start(app: &mut App, o: &Open, f: &Form) {
    let open = o.clone();
    let out = f.out.path();
    let target = out.clone();
    let (no_loader, memory) = (!f.loader, format!("{}G", f.memory));
    let gc = f.gc;
    let from = o.path.clone();
    app.view.server.done = None;
    app.spawn(
        Slot::Write,
        "Building the server pack",
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            build_server(ctx, &pack, &a, &target, no_loader, Some(&memory), gc)
        },
        move |app, r| match r {
            Ok((report, notes)) => {
                if app.page != crate::nav::Page::Server {
                    app.toast_wrote(&out);
                }
                if app.open.as_ref().is_some_and(|o| o.path == from) {
                    app.view.server.form = None;
                    app.view.server.done = Some((out, report, tidy(notes)));
                }
            }
            Err(e) => app.write_failed("Couldn't build the server pack", e),
        },
    );
}
