//! What are these jars? Looked up by hash.

use super::tidy;
use crate::app::{App, Load};
use crate::files::{self, Ask};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::cmd::scan::{Row, identify};
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    found: Load<(Vec<Row>, Vec<String>)>,
}

pub fn start(app: &mut App, paths: Vec<PathBuf>) {
    app.spawn(
        Slot::Scan,
        "Identifying files",
        move |ctx| {
            let r = identify(ctx, &paths)?;
            ctx.net.check_cancel()?;
            Ok(r)
        },
        |app, r| {
            app.tools.identify.found = match r {
                Ok((rows, notes)) => Load::Done((rows, tidy(notes))),
                Err(e) => Load::Failed(e),
            }
        },
    );
}

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(
        ui,
        "Identify jars",
        "Finds out what loose jars and zips are, by looking up their hash. Drop files or a folder here.",
    );
    let mut ask = None;
    ui.horizontal(|ui| {
        if w::primary(ui, "Choose files").clicked() {
            ask = Some(Ask::Jars);
        }
        if w::button(ui, "Choose a folder").clicked() {
            ask = Some(Ask::Folder);
        }
        if app.busy(Slot::Scan) {
            w::muted(ui, "Looking them up.");
        }
    });
    ui.add_space(6.0);
    w::scroll(ui, "identify", |ui| match &app.tools.identify.found {
        Load::Not => {}
        Load::Failed(e) => w::failed(ui, "That didn't work", e),
        Load::Done((rows, notes)) => {
            let known = rows
                .iter()
                .filter(|r| r.modrinth.is_some() || r.curseforge.is_some())
                .count();
            ui.label(w::bold(
                format!("{known} of {} found", w::n(rows.len(), "file")),
                17.0,
            ));
            let p = pal(ui);
            for r in rows {
                w::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        app.images.icon(ui, 36.0, r.icon.as_deref(), &r.name);
                        ui.vertical(|ui| {
                            ui.set_max_width(ui.available_width() - 190.0);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(w::bold(&r.name, 15.0));
                                ui.label(&r.version);
                                w::chip(ui, &r.what(), p.text2);
                            });
                            let ids = if r.mod_ids.is_empty() {
                                String::new()
                            } else {
                                format!(" (id {})", r.mod_ids.join(", "))
                            };
                            w::small(ui, format!("{}{ids}", r.file));
                        });
                        w::right(ui, |ui| {
                            for (name, l) in
                                [("CurseForge", &r.curseforge), ("Modrinth", &r.modrinth)]
                            {
                                if let Some(l) = l
                                    && w::quiet(ui, name).on_hover_text(l).clicked()
                                {
                                    files::open_link(l);
                                }
                            }
                            if r.modrinth.is_none() && r.curseforge.is_none() {
                                w::small(ui, "Not found online");
                            }
                        });
                    });
                });
            }
            w::notes(ui, notes);
        }
    });
    if let Some(a) = ask {
        app.ask(a, None, start);
    }
}
