//! What changed between two packs.

use super::tidy;
use crate::app::{App, Load};
use crate::files::{self, Ask};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, RichText, Ui};
use packbun_core::analyze::{Want, analyze};
use packbun_core::cmd::diff::{Diff, compute, markdown};
use packbun_core::model::Kind;
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    old: String,
    new: String,
    found: Load<(Diff, Vec<String>)>,
}

pub fn dropped(app: &mut App, v: Vec<PathBuf>) {
    let s = &mut app.tools.compare;
    for p in v {
        let p = p.display().to_string();
        if s.old.is_empty() {
            s.old = p;
        } else {
            s.new = p;
        }
    }
}

/// One of the two packs: a path and ways to fill it in.
fn pick(ui: &mut Ui, label: &str, text: &mut String, open: Option<&str>) -> Option<Ask> {
    let mut ask = None;
    ui.label(label);
    ui.horizontal(|ui| {
        let room = if open.is_some() { 350.0 } else { 220.0 };
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(ui.available_width() - room)
                .hint_text("Drop a pack here or choose one")
                .margin(egui::Margin::symmetric(10, 8)),
        );
        if w::button(ui, "Pack file").clicked() {
            ask = Some(Ask::Pack);
        }
        if w::button(ui, "Folder").clicked() {
            ask = Some(Ask::Folder);
        }
        if let Some(o) = open
            && w::button(ui, "The open pack").clicked()
        {
            *text = o.to_string();
        }
    });
    ask
}

pub fn show(app: &mut App, ui: &mut Ui) {
    w::title(
        ui,
        "Compare packs",
        "Added, removed and updated mods, and changed config files, between two versions of a pack.",
    );
    let open = app.open.as_ref().map(|o| o.path.display().to_string());
    let busy = app.busy(Slot::Compare);
    let s = &mut app.tools.compare;
    let mut asks = [None, None];
    let mut go = false;
    let mut save = false;
    w::scroll(ui, "compare", |ui| {
        w::card(ui, |ui| {
            asks[0] = pick(ui, "Older pack", &mut s.old, open.as_deref());
            asks[1] = pick(ui, "Newer pack", &mut s.new, open.as_deref());
            ui.horizontal(|ui| {
                let ready = !s.old.trim().is_empty() && !s.new.trim().is_empty();
                ui.add_enabled_ui(ready && !busy, |ui| {
                    go = w::primary(ui, "Compare").clicked();
                });
                if w::button(ui, "Swap").clicked() {
                    std::mem::swap(&mut s.old, &mut s.new);
                }
                if busy {
                    w::muted(ui, "Working on it.");
                }
            });
        });
        match &s.found {
            Load::Not => {}
            Load::Failed(e) => w::failed(ui, "Couldn't compare them", e),
            Load::Done((d, notes)) => {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(w::bold(format!("{} → {}", d.old, d.new), 17.0));
                    w::right(ui, |ui| save = w::button(ui, "Save as changelog").clicked());
                });
                result(ui, d);
                w::notes(ui, notes);
            }
        }
    });
    if go {
        start(app);
    }
    for (i, a) in asks.into_iter().enumerate() {
        if let Some(a) = a {
            app.ask(a, None, move |app, v| {
                if let Some(p) = v.first() {
                    let p = p.display().to_string();
                    let s = &mut app.tools.compare;
                    if i == 0 {
                        s.old = p;
                    } else {
                        s.new = p;
                    }
                }
            });
        }
    }
    if save && let Some((d, _)) = app.tools.compare.found.done() {
        let md = markdown(d);
        app.ask(
            Ask::Save("CHANGELOG.md".into(), "Markdown", "md"),
            None,
            move |app, v| {
                let Some(p) = v.into_iter().next() else {
                    return;
                };
                match packbun_core::net::write_atomic(&p, md.as_bytes()) {
                    Ok(()) => app.toast_wrote(&p),
                    Err(e) => app.fail("Couldn't write the changelog", format!("{e:#}")),
                }
            },
        );
    }
    let _ = files::show_in_folder;
}

fn result(ui: &mut Ui, d: &Diff) {
    let p = pal(ui);
    let mut any = false;
    for (what, change) in [("Minecraft", &d.minecraft), ("Loader", &d.loader)] {
        if let Some((a, b)) = change {
            any = true;
            ui.label(format!("{what}: {a} → {b}"));
        }
    }
    let kind = |k: Kind| {
        if k == Kind::Mod {
            String::new()
        } else {
            format!("  {}", k.label())
        }
    };
    let mut list = |ui: &mut Ui, title: &str, c, rows: Vec<(String, String)>| {
        if rows.is_empty() {
            return;
        }
        any = true;
        ui.add_space(4.0);
        w::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(w::bold(format!("{title} ({})", rows.len()), 15.0).color(c));
            for (a, b) in rows {
                ui.horizontal_wrapped(|ui| {
                    ui.label(a);
                    ui.label(RichText::new(b).color(p.text2));
                });
            }
        });
    };
    let item = |i: &packbun_core::cmd::diff::Item| {
        (i.name.clone(), format!("{}{}", i.version, kind(i.kind)))
    };
    list(ui, "Added", p.ok, d.added.iter().map(item).collect());
    list(ui, "Removed", p.bad, d.removed.iter().map(item).collect());
    list(
        ui,
        "Updated",
        p.accent_ink,
        d.updated
            .iter()
            .map(|(a, b)| {
                (
                    b.name.clone(),
                    format!("{} → {}{}", a.version, b.version, kind(b.kind)),
                )
            })
            .collect(),
    );
    let configs: Vec<(String, String)> = [
        (&d.config_added, "added"),
        (&d.config_changed, "changed"),
        (&d.config_removed, "removed"),
    ]
    .into_iter()
    .flat_map(|(v, what)| v.iter().map(move |p| (p.clone(), what.to_string())))
    .collect();
    let n = configs.len();
    list(
        ui,
        "Config files",
        p.text,
        configs.into_iter().take(200).collect(),
    );
    if n > 200 {
        w::small(ui, format!("...and {} more", n - 200));
    }
    if !any {
        w::card(ui, |ui| w::muted(ui, "No changes between the two."));
    }
}

fn start(app: &mut App) {
    let clean = |s: &str| PathBuf::from(s.trim().trim_matches('"'));
    let (old, new) = (clean(&app.tools.compare.old), clean(&app.tools.compare.new));
    app.spawn(
        Slot::Compare,
        "Comparing",
        move |ctx| {
            let mut op = packbun_core::pack::read(&old)?;
            let mut np = packbun_core::pack::read(&new)?;
            let oa = analyze(ctx, &mut op, &Want::lookups());
            let na = analyze(ctx, &mut np, &Want::lookups());
            ctx.net.check_cancel()?;
            Ok(compute(&op, &oa, &np, &na))
        },
        |app, r| {
            app.tools.compare.found = match r {
                Ok((d, notes)) => Load::Done((d, tidy(notes))),
                Err(e) => Load::Failed(e),
            }
        },
    );
}
