//! Dead weight and easy wins, each with its own switch, plus Java advice.

use super::{finding, follow};
use crate::app::{App, Open};
use crate::jobs::Slot;
use crate::review::{Review, Tone, line};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Ui};
use packbun_core::analyze::Analysis;
use packbun_core::cmd::optimize::{Plan, apply_plan, java_for, jvm_flags, memory_for, plan};
use packbun_core::model::{Format, Kind, Pack};
use std::sync::Arc;

pub struct State {
    plan: Option<(Arc<Analysis>, Arc<Plan>)>,
    drop: bool,
    /// Disabled files. On for packs; in an instance they're switched off on purpose.
    disabled: Option<bool>,
    mark: bool,
    relink: bool,
    junk: bool,
    obsolete: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            plan: None,
            drop: true,
            disabled: None,
            mark: true,
            relink: true,
            junk: true,
            obsolete: false,
        }
    }
}

/// Findings that have a switch of their own.
const SWITCHED: &[&str] = &[
    "disabled",
    "duplicate",
    "client-only",
    "bundled-on-modrinth",
    "junk-overrides",
];

fn names(pack: &Pack, a: &Analysis, list: impl IntoIterator<Item = usize>) -> String {
    let mut v: Vec<String> = list.into_iter().map(|i| a.name(pack, i)).collect();
    v.sort();
    v.join(", ")
}

fn switch(ui: &mut Ui, on: &mut bool, count: usize, title: String, text: &str, list: String) {
    if count == 0 {
        return;
    }
    w::card(ui, |ui| {
        ui.checkbox(on, w::bold(title, 14.5));
        w::muted(ui, text);
        w::small(ui, packbun_core::report::clip(&list, 400));
    });
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(
        ui,
        "Clean up",
        "Dead weight and easy wins. Pick what you want done.",
    );
    let Some(a) = o.analysis.clone() else {
        if app.busy(Slot::Names) || app.busy(Slot::Check) {
            w::muted(
                ui,
                "Waiting for the mod lookup. Progress is in the sidebar.",
            );
        } else if super::start_card(
            ui,
            "The mods haven't been looked up yet.",
            "Look them up",
            false,
        ) {
            app.look_up();
        }
        return;
    };
    let s = &mut app.view.cleanup;
    if s.plan.as_ref().is_none_or(|(x, _)| !Arc::ptr_eq(x, &a)) {
        s.plan = Some((a.clone(), Arc::new(plan(&o.pack, &a))));
    }
    let Some((_, pl)) = s.plan.clone() else {
        return;
    };
    let folder = o.pack.format == Format::Folder;
    let (mut off, mut dup): (Vec<usize>, Vec<usize>) = pl
        .drop
        .iter()
        .partition(|&&i| o.pack.entries[i].is_disabled());
    off.sort();
    dup.sort();
    let mut drop_off = s.disabled.unwrap_or(!folder);
    // An instance folder has nowhere to store the client-only mark.
    let marks = if folder { 0 } else { pl.mark_client.len() };
    let work = [
        (s.drop, dup.len()),
        (drop_off, off.len()),
        (s.mark, marks),
        (s.relink, pl.relink.len()),
        (s.junk, pl.junk.len()),
        (s.obsolete, pl.obsolete.len()),
    ];
    let any = work.iter().any(|(_, n)| *n > 0);
    let chosen = work.iter().any(|(on, n)| *on && *n > 0);
    let mut apply = false;
    if any {
        w::action_bar(ui, "clean", |ui| {
            ui.add_enabled_ui(chosen, |ui| {
                apply = w::primary(ui, "Clean up").clicked();
            });
            w::muted(ui, "You'll see the changes before anything is written.");
        });
    }
    let mut fix = None;
    w::scroll(ui, "cleanup", |ui| {
        if !any {
            w::card(ui, |ui| w::muted(ui, "Nothing to clean up."));
        }
        let pack = &o.pack;
        let files = |v: &mut dyn Iterator<Item = usize>| {
            let v: Vec<&str> = v.map(|i| pack.entries[i].file_name()).collect();
            v.join(", ")
        };
        switch(
            ui,
            &mut s.drop,
            dup.len(),
            format!("Remove {}", w::n(dup.len(), "older duplicate")),
            "The same mod is in the pack twice. The newest stays.",
            files(&mut dup.iter().copied()),
        );
        switch(
            ui,
            &mut drop_off,
            off.len(),
            format!("Remove {}", w::n(off.len(), "disabled file")),
            if folder {
                "Files you switched off in the launcher. Off by default, in case you want them back."
            } else {
                "Everyone downloads them and the game never loads them."
            },
            files(&mut off.iter().copied()),
        );
        switch(
            ui,
            &mut s.mark,
            marks,
            format!("Mark {} as client-only", w::n(pl.mark_client.len(), "mod")),
            "Servers won't download what's marked.",
            names(pack, &a, pl.mark_client.iter().copied()),
        );
        switch(
            ui,
            &mut s.relink,
            pl.relink.len(),
            format!(
                "Turn {} into downloads",
                w::n(pl.relink.len(), "bundled file")
            ),
            "They're inside the pack file but also on Modrinth. Linking them makes the pack smaller and settles the question of redistributing them.",
            names(pack, &a, pl.relink.iter().copied()),
        );
        switch(
            ui,
            &mut s.junk,
            pl.junk.len(),
            format!("Remove {}", w::n(pl.junk.len(), "leftover file")),
            "Logs, backups and system files that ended up in the pack.",
            pl.junk
                .iter()
                .map(|&i| pack.overrides[i].path.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        switch(
            ui,
            &mut s.obsolete,
            pl.obsolete.len(),
            format!("Remove {}", w::n(pl.obsolete.len(), "obsolete mod")),
            "Newer Minecraft versions or other mods do their job. Off by default: check that nothing needs them.",
            names(pack, &a, pl.obsolete.iter().copied()),
        );
        let rest: Vec<_> = pl
            .findings
            .iter()
            .filter(|f| !SWITCHED.contains(&f.code.as_str()))
            .filter(|f| f.code != "obsolete")
            .collect();
        if !rest.is_empty() {
            w::section(ui, "Also worth a look");
            for f in rest {
                fix = finding(ui, f, true).or(fix.take());
            }
        }
        java(ui, &o);
    });
    s.disabled = Some(drop_off);
    if let Some(f) = fix {
        follow(app, f);
    }
    if apply {
        propose(app, &o, &a, &pl);
    }
}

fn java(ui: &mut Ui, o: &Open) {
    w::section(ui, "Java and memory");
    let pack = &o.pack;
    let mods = pack.mods().filter(|e| !e.is_disabled()).count();
    let shaders = pack.count(Kind::ShaderPack) > 0;
    let java = java_for(&pack.minecraft);
    let mem = memory_for(mods, shaders);
    let flags = jvm_flags(java);
    w::card(ui, |ui| {
        ui.label(w::bold(
            format!(
                "Java {java}, {mem} GB of memory for {}{}",
                w::n(mods, "mod"),
                if shaders { " with shaders" } else { "" }
            ),
            15.0,
        ));
        w::muted(
            ui,
            "Past what the pack needs, more memory only makes the pauses longer. Leave at least 4 GB for the system.",
        );
        egui::Frame::new()
            .fill(pal(ui).surface2)
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("-Xmx{mem}G {flags}")).monospace(),
                    )
                    .wrap()
                    .selectable(true),
                );
            });
        if w::button(ui, "Copy Java arguments").clicked() {
            ui.ctx().copy_text(format!("-Xmx{mem}G {flags}"));
        }
    });
}

fn propose(app: &mut App, o: &Open, a: &Analysis, pl: &Plan) {
    let s = &app.view.cleanup;
    let mut chosen = pl.clone();
    let (folder, dup, off) = (
        o.pack.format == Format::Folder,
        s.drop,
        s.disabled.unwrap_or(true),
    );
    chosen.drop.retain(|&i| {
        if o.pack.entries[i].is_disabled() {
            off
        } else {
            dup
        }
    });
    if !s.mark || folder {
        chosen.mark_client.clear();
    }
    if !s.relink {
        chosen.relink.clear();
    }
    if !s.junk {
        chosen.junk.clear();
    }
    let mut new = (*o.pack).clone();
    let changes = apply_plan(&mut new, a, &chosen, s.obsolete);
    let mut lines: Vec<_> = changes
        .into_iter()
        .map(|c| line(Tone::Change, packbun_core::cmd::info::capitalize(&c)))
        .collect();
    let mut gone: Vec<usize> = chosen.drop.iter().copied().collect();
    if s.obsolete {
        gone.extend(&chosen.obsolete);
    }
    gone.sort();
    gone.dedup();
    for &i in &gone {
        lines.push(line(Tone::Remove, o.pack.entries[i].file_name()));
    }
    for i in packbun_core::cmd::add::dependents(&o.pack, a, &gone) {
        lines.push(line(
            Tone::Info,
            format!("{} uses something on this list", a.name(&o.pack, i)),
        ));
    }
    for &i in &chosen.junk {
        lines.push(line(Tone::Remove, &o.pack.overrides[i].path));
    }
    let title = format!("Clean up {}", o.pack.name);
    let r = Review::new(o, title, new, lines);
    app.propose(r);
}
