//! Search Modrinth (and CurseForge with a key) and add from there.

use super::{Project, picked_bar, project, tidy};
use crate::app::{App, Load};
use crate::jobs::Slot;
use crate::widgets as w;
use eframe::egui::{self, Ui};
use packbun_core::cmd::search::{Row, find};
use packbun_core::report::count;
use packbun_core::{ProjectType, SourceSel};
use std::collections::HashSet;

pub struct State {
    query: String,
    kind: ProjectType,
    found: Load<Found>,
    started: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            query: String::new(),
            kind: ProjectType::Mod,
            found: Load::Not,
            started: false,
        }
    }
}

struct Found {
    rows: Vec<Row>,
    notes: Vec<String>,
}

const KINDS: [(ProjectType, &str); 4] = [
    (ProjectType::Mod, "Mods"),
    (ProjectType::Resourcepack, "Resource packs"),
    (ProjectType::Shader, "Shaders"),
    (ProjectType::Datapack, "Data packs"),
];

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(
        ui,
        "Search and add",
        &format!(
            "Results fit {} {}. Required dependencies come along.",
            o.pack.loader, o.pack.minecraft
        ),
    );
    picked_bar(app, ui);
    let s = &mut app.view.add;
    let mut go = !s.started && !app.store.offline;
    ui.horizontal(|ui| {
        let r = w::search_field(
            ui,
            "addsearch",
            &mut s.query,
            "Search, or leave empty for the most downloaded",
            360.0,
        );
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            r.request_focus();
        }
        go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        go |= w::primary(ui, "Search").clicked();
    });
    ui.horizontal(|ui| {
        for (k, name) in KINDS {
            go |= ui.selectable_value(&mut s.kind, k, name).changed();
        }
    });
    ui.add_space(4.0);
    let busy = app.jobs.iter().any(|j| j.slot == Slot::Search);
    let s = &app.view.add;
    w::scroll(ui, "add", |ui| match &s.found {
        Load::Not => {
            if app.store.offline {
                w::muted(
                    ui,
                    "Offline mode is on, so there's nothing to search. Turn it off in Settings.",
                );
            } else if busy {
                w::muted(ui, "Searching.");
            }
        }
        Load::Failed(e) => w::failed(ui, "The search didn't work", e),
        Load::Done(f) => {
            if f.rows.is_empty() {
                w::muted(ui, "No results. Try fewer words, or another kind.");
            }
            // What's in the pack already, by project id and slug.
            let have: HashSet<String> = o
                .analysis
                .iter()
                .flat_map(|a| a.infos.iter())
                .flat_map(|i| {
                    let mr = i.mr.as_ref().map(|v| v.project_id.clone());
                    let cf = i.cf.as_ref().map(|f| format!("cf:{}", f.mod_id));
                    mr.into_iter().chain(cf)
                })
                .collect();
            for r in &f.rows {
                let key = r.add_name();
                let picked = app.view.picked.contains_key(&key);
                let from = if r.source == "curseforge" {
                    ", CurseForge"
                } else {
                    ""
                };
                let on = project(
                    &mut app.images,
                    ui,
                    Project {
                        title: &r.title,
                        sub: format!("{} downloads{from}", count(r.downloads)),
                        text: &r.description,
                        icon: r.icon.as_deref(),
                        link: &r.link,
                    },
                    picked,
                    have.contains(&r.id) || have.contains(&key),
                );
                if on && !picked {
                    app.view.picked.insert(key, r.title.clone());
                } else if !on && picked {
                    app.view.picked.remove(&key);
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
    let Some(o) = &app.open else { return };
    app.view.add.started = true;
    if app.store.offline {
        return;
    }
    let (q, kind) = (app.view.add.query.trim().to_string(), app.view.add.kind);
    let (loader, mc) = (o.pack.loader, o.pack.minecraft.clone());
    let path = o.path.clone();
    app.spawn(
        Slot::Search,
        "Searching",
        move |ctx| {
            let mc = (!mc.is_empty()).then_some(mc.as_str());
            find(ctx, &q, kind, Some(loader), mc, SourceSel::Both, 30)
        },
        move |app, r| {
            if app.open.as_ref().is_none_or(|o| o.path != path) {
                return;
            }
            app.view.add.found = match r {
                Ok(((rows, notes), _)) => Load::Done(Found {
                    rows,
                    notes: tidy(notes),
                }),
                Err(e) => Load::Failed(e),
            }
        },
    );
}
