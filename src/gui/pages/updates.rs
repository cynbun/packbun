//! Newer versions, picked one by one.

use super::{needs_minecraft, start_card, tidy};
use crate::app::{App, Load, looked_up};
use crate::jobs::Slot;
use crate::review::{Review, Tone, line};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, RichText, Ui};
use packbun_core::cmd::updates::{Update, apply_updates, compute};
use std::collections::BTreeSet;

pub struct Found {
    pub list: Vec<Update>,
    notes: Vec<String>,
}

#[derive(Default)]
pub struct State {
    picked: BTreeSet<usize>,
    beta: bool,
}

pub fn start(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    if needs_minecraft(app) {
        return;
    }
    app.view.updates = Load::Not;
    let beta = app.view.updates_ui.beta;
    app.spawn(
        Slot::Updates,
        "Looking for updates",
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            ctx.net.monitor.hint("asking what's newest");
            let list = compute(ctx, &pack, &a, beta);
            ctx.net.check_cancel()?;
            Ok(list)
        },
        |app, r| {
            app.view.updates = match r {
                Ok((list, notes)) => {
                    app.view.updates_ui.picked = (0..list.len()).collect();
                    Load::Done(Found {
                        list,
                        notes: tidy(notes),
                    })
                }
                Err(e) => Load::Failed(e),
            }
        },
    );
}

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(
        ui,
        "Updates",
        "Newer versions that fit the pack's loader and Minecraft version.",
    );
    let busy = app.busy(Slot::Updates);
    let preparing = app.busy(Slot::Prepare);
    let s = &mut app.view.updates_ui;
    let mut again = false;
    let mut apply = false;
    if let Load::Done(f) = &app.view.updates
        && !f.list.is_empty()
    {
        w::action_bar(ui, "upd", |ui| {
            ui.add_enabled_ui(!s.picked.is_empty() && !preparing, |ui| {
                apply = w::primary(ui, &format!("Update {}", s.picked.len())).clicked();
            });
            if w::button(ui, "Pick all").clicked() {
                s.picked = (0..f.list.len()).collect();
            }
            if w::button(ui, "Pick none").clicked() {
                s.picked.clear();
            }
        });
    }
    w::scroll(ui, "updates", |ui| match &app.view.updates {
        Load::Not => {
            let text = "Only release versions are offered, unless a mod is already on a beta.";
            again = start_card(ui, text, "Look for updates", busy);
            if !busy {
                ui.checkbox(&mut s.beta, "Also offer betas and alphas");
            }
        }
        Load::Failed(e) => {
            w::failed(ui, "Looking for updates didn't work", e);
            again = !busy && w::button(ui, "Try again").clicked();
        }
        Load::Done(f) => {
            let p = pal(ui);
            ui.horizontal(|ui| {
                ui.label(w::bold(
                    if f.list.is_empty() {
                        "Everything is up to date".to_string()
                    } else {
                        w::n(f.list.len(), "update")
                    },
                    17.0,
                ));
                w::right(ui, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        again = w::button(ui, "Look again").clicked();
                    });
                    again |= ui.checkbox(&mut s.beta, "Betas too").changed();
                });
            });
            ui.add_space(2.0);
            w::card(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, u) in f.list.iter().enumerate() {
                    let mut on = s.picked.contains(&i);
                    let icon = app
                        .open
                        .as_ref()
                        .and_then(|o| o.analysis.as_ref())
                        .and_then(|a| a.icon(u.index));
                    ui.horizontal(|ui| {
                        ui.set_min_height(38.0);
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                s.picked.insert(i);
                            } else {
                                s.picked.remove(&i);
                            }
                        }
                        app.images.icon(ui, 28.0, icon.as_deref(), &u.name);
                        let half = ui.available_width() * 0.44;
                        ui.allocate_ui(egui::vec2(half, 30.0), |ui| {
                            ui.set_min_width(half);
                            ui.add(egui::Label::new(w::bold(&u.name, 14.5)).truncate());
                        });
                        let c = packbun_core::report::clip;
                        ui.label(RichText::new(c(&u.from, 26)).color(p.text2))
                            .on_hover_text(&u.from);
                        ui.label(RichText::new("→").color(p.accent_ink));
                        ui.add(egui::Label::new(c(&u.to, 26)).truncate())
                            .on_hover_text(&u.to);
                        if u.channel == "beta" || u.channel == "alpha" {
                            w::chip(ui, &u.channel, p.warn);
                        }
                    });
                }
                if f.list.is_empty() {
                    w::muted(ui, "Nothing newer for this loader and Minecraft version.");
                }
            });
            w::notes(ui, &f.notes);
        }
    });
    if again {
        start(app);
    }
    if apply {
        propose(app);
    }
}

fn propose(app: &mut App) {
    let Some(open) = app.open.clone() else { return };
    let Some(f) = app.view.updates.done() else {
        return;
    };
    let ups: Vec<Update> = app
        .view
        .updates_ui
        .picked
        .iter()
        .filter_map(|&i| f.list.get(i).cloned())
        .collect();
    app.spawn(
        Slot::Prepare,
        "Preparing the updates",
        move |ctx| {
            let (pack, _) = looked_up(ctx, &open);
            let mut new = (*pack).clone();
            apply_updates(ctx, &mut new, &ups)?;
            let lines = ups
                .iter()
                .map(|u| line(Tone::Change, format!("{}: {} → {}", u.name, u.from, u.to)))
                .collect();
            Ok((new, lines, ups.len()))
        },
        |app, r| match r {
            Ok(((new, lines, n), _)) => {
                let Some(open) = &app.open else { return };
                let title = format!("Update {} in {}", w::n(n, "file"), open.pack.name);
                let r = Review::new(open, title, new, lines);
                app.propose(r);
            }
            Err(e) => app.fail("Couldn't prepare the updates", e),
        },
    );
}
