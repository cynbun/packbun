//! Compatibility check.

use super::{finding, follow, propose_add, start_card, tidy};
use crate::app::{App, Load};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::cmd::check::check_pack;
use packbun_core::report::{Finding, Fix, Severity, summary_line};
use std::sync::Arc;

pub struct Found {
    pub findings: Vec<Finding>,
    notes: Vec<String>,
    mods: usize,
    read: usize,
}

pub fn start(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    app.view.check = Load::Not;
    app.spawn(
        Slot::Check,
        "Checking for problems",
        move |ctx| {
            let mut pack = (*open.pack).clone();
            let mut c = check_pack(ctx, &mut pack, false);
            ctx.net.check_cancel()?;
            for f in &mut c.findings {
                if f.code == "loader-version" {
                    f.fix = Some(Fix::Platform);
                }
            }
            c.findings.sort_by_key(|f| f.severity);
            Ok((pack, c))
        },
        |app, r| match r {
            Ok(((pack, c), notes)) => {
                let read = c.analysis.infos.iter().filter(|i| i.meta.is_some()).count();
                app.view.check = Load::Done(Found {
                    mods: pack.count(packbun_core::model::Kind::Mod),
                    read,
                    findings: c.findings,
                    notes: tidy(notes.clone()),
                });
                // This analysis knows more (the jars are all read), so keep it.
                app.set_analysis(Arc::new(pack), Arc::new(c.analysis), notes);
            }
            Err(e) => app.view.check = Load::Failed(e),
        },
    );
}

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(
        ui,
        "Problems",
        "Missing or wrong dependencies, mods that break each other, duplicates, wrong loader or Minecraft version.",
    );
    let busy = app.busy(Slot::Check);
    let mut again = false;
    let mut fix = None;
    let mut add_all = Vec::new();
    w::scroll(ui, "problems", |ui| match &app.view.check {
        Load::Not => {
            let text = "Jars the pack links to are downloaded once so their own dependency info can be read. They stay in the cache for installs and server packs.";
            again = start_card(ui, text, "Check the pack", busy);
        }
        Load::Failed(e) => {
            w::failed(ui, "The check didn't finish", e);
            again = !busy && w::button(ui, "Try again").clicked();
        }
        Load::Done(f) => {
            ui.horizontal(|ui| {
                if f.findings.is_empty() {
                    let ok = pal(ui).ok;
                    ui.label(w::bold("No problems found", 17.0).color(ok));
                } else {
                    ui.label(w::bold(summary_line(&f.findings), 17.0));
                }
                w::right(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        again = w::button(ui, "Check again").clicked();
                    });
                });
            });
            w::small(ui, format!("Read {} of {}", f.read, w::n(f.mods, "mod")));
            let mut missing: Vec<String> = f
                .findings
                .iter()
                .filter(|x| x.severity == Severity::Error)
                .filter_map(|x| match &x.fix {
                    Some(Fix::Add(t)) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            missing.sort();
            missing.dedup();
            if missing.len() > 1
                && w::primary(ui, &format!("Add all {} missing mods", missing.len())).clicked()
            {
                add_all = missing;
            }
            ui.add_space(4.0);
            for x in &f.findings {
                fix = finding(ui, x, true).or(fix.take());
            }
            w::notes(ui, &f.notes);
        }
    });
    if again {
        start(app);
    }
    if !add_all.is_empty() {
        propose_add(app, add_all, false);
    }
    if let Some(f) = fix {
        follow(app, f);
    }
}
