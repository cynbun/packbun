//! Things that would fit the pack, checked live on Modrinth.

use super::{Project, needs_minecraft, picked_bar, project, start_card, tidy};
use crate::app::{App, Load, looked_up};
use crate::jobs::Slot;
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::cmd::recommend::{Rec, Report, collect};
use packbun_core::report::count;

pub struct Found {
    report: Report,
    notes: Vec<String>,
}

pub fn start(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    if needs_minecraft(app) {
        return;
    }
    if app.store.offline {
        app.fail(
            "Offline mode is on",
            "Suggestions are checked live on Modrinth. Turn offline mode off in Settings.",
        );
        return;
    }
    app.view.suggest = Load::Not;
    app.spawn(
        Slot::Suggest,
        "Finding suggestions",
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            let r = collect(ctx, &pack, &a, None, 5, 25);
            ctx.net.check_cancel()?;
            Ok(r)
        },
        |app, r| {
            app.view.suggest = match r {
                Ok((report, notes)) => Load::Done(Found {
                    report,
                    notes: tidy(notes),
                }),
                Err(e) => Load::Failed(e),
            }
        },
    );
}

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(
        ui,
        "Suggestions",
        "Every suggestion has a version for your loader and Minecraft version. What a mod needs is added with it.",
    );
    picked_bar(app, ui);
    let busy = app.busy(Slot::Suggest);
    let mut again = false;
    w::scroll(ui, "suggest", |ui| match &app.view.suggest {
        Load::Not => {
            let text = "Looks for performance mods you don't have, things that go well with your mods, add-ons and fixes, shaders and resource packs.";
            again = start_card(ui, text, "Find suggestions", busy);
        }
        Load::Failed(e) => {
            w::failed(ui, "Finding suggestions didn't work", e);
            again = !busy && w::button(ui, "Try again").clicked();
        }
        Load::Done(f) => {
            let r = &f.report;
            let have: Vec<&str> = app
                .open
                .iter()
                .filter_map(|o| o.analysis.as_ref())
                .flat_map(|a| a.infos.iter())
                .filter_map(|i| i.mrp.as_ref().map(|p| p.slug.as_str()))
                .collect();
            let parts: [(&str, &Vec<Rec>); 5] = [
                ("Performance", &r.performance),
                ("Goes well with what you have", &r.pairings),
                ("Add-ons and fixes for your mods", &r.addons),
                ("Shaders", &r.shaders),
                ("Resource packs", &r.resourcepacks),
            ];
            let mut any = false;
            for (title, recs) in parts {
                if recs.is_empty() {
                    continue;
                }
                any = true;
                w::section(ui, title);
                let mut last = None;
                for rec in recs {
                    if rec.for_mod.is_some() && rec.for_mod != last {
                        last = rec.for_mod.clone();
                        w::small(ui, format!("For {}", last.as_deref().unwrap_or("")));
                    }
                    let picked = app.view.picked.contains_key(&rec.slug);
                    let on = project(
                        &mut app.images,
                        ui,
                        Project {
                            title: &rec.title,
                            sub: if rec.downloads > 0 {
                                format!("{} downloads", count(rec.downloads))
                            } else {
                                String::new()
                            },
                            text: &rec.why,
                            icon: rec.icon.as_deref(),
                            link: &rec.link,
                        },
                        picked,
                        have.contains(&rec.slug.as_str()),
                    );
                    if on && !picked {
                        app.view.picked.insert(rec.slug.clone(), rec.title.clone());
                    } else if !on && picked {
                        app.view.picked.remove(&rec.slug);
                    }
                }
            }
            if !any {
                w::muted(ui, "Nothing to suggest for this pack.");
            }
            w::notes(ui, &f.notes);
        }
    });
    if again {
        start(app);
    }
}
