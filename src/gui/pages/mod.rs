//! One file per page. Each has a `show(app, ui)`.

pub mod add;
pub mod cleanup;
pub mod compare;
pub mod convert;
pub mod crash;
pub mod home;
pub mod identify;
pub mod install;
pub mod installed;
pub mod mods;
pub mod overview;
pub mod problems;
pub mod server;
pub mod settings;
pub mod suggestions;
pub mod updates;
pub mod upgrade;

use crate::app::{App, Load, looked_up, missing_minecraft};
use crate::jobs::Slot;
use crate::nav::Page;
use crate::review::{self, Line, Review, Tone, line};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, RichText, Ui};
use packbun_core::brand::{BIN, NAME};
use packbun_core::cmd::add::{Event, resolve};
use packbun_core::report::{Finding, Fix, Severity};
use std::collections::BTreeMap;

/// Page state for the open pack; starts fresh when another one is opened.
#[derive(Default)]
pub struct View {
    pub mods: mods::State,
    pub check: Load<problems::Found>,
    pub updates: Load<updates::Found>,
    pub updates_ui: updates::State,
    pub suggest: Load<suggestions::Found>,
    /// Picked to add: what `add` takes, and the title.
    pub picked: BTreeMap<String, String>,
    pub cleanup: cleanup::State,
    pub upgrade: upgrade::State,
    pub add: add::State,
    pub convert: convert::State,
    pub server: server::State,
    pub install: install::State,
    pub overview: overview::State,
}

/// Page state that doesn't depend on a pack.
#[derive(Default)]
pub struct Tools {
    pub compare: compare::State,
    pub crash: crash::State,
    pub identify: identify::State,
    pub installed: installed::State,
    /// Minecraft releases, newest first. Empty until loaded.
    pub versions: Vec<String>,
    versions_asked: bool,
    pub cache: Option<(u64, u64)>,
    pub clear_asked: bool,
    /// Recent packs that aren't there any more, and when that was looked up.
    pub gone: std::collections::HashSet<std::path::PathBuf>,
    pub gone_at: Option<std::time::Instant>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    match app.page {
        Page::Home => home::show(app, ui),
        Page::Installed => installed::show(app, ui),
        Page::Overview => overview::show(app, ui),
        Page::Mods => mods::show(app, ui),
        Page::Problems => problems::show(app, ui),
        Page::Updates => updates::show(app, ui),
        Page::Suggestions => suggestions::show(app, ui),
        Page::Cleanup => cleanup::show(app, ui),
        Page::Upgrade => upgrade::show(app, ui),
        Page::Add => add::show(app, ui),
        Page::Convert => convert::show(app, ui),
        Page::Server => server::show(app, ui),
        Page::Install => install::show(app, ui),
        Page::Compare => compare::show(app, ui),
        Page::Crash => crash::show(app, ui),
        Page::Identify => identify::show(app, ui),
        Page::Settings => settings::show(app, ui),
    }
}

/// Gets the list of Minecraft versions once.
pub fn load_versions(app: &mut App) {
    if app.tools.versions_asked {
        return;
    }
    app.tools.versions_asked = true;
    app.spawn(
        Slot::Versions,
        "Getting Minecraft versions",
        |ctx| ctx.mr().game_versions(),
        |app, r| {
            // Without the list the version can still be typed in.
            if let Ok((v, _)) = r {
                app.tools.versions = v;
            }
        },
    );
}

/// A Minecraft version: typed, or picked from the list.
pub fn version_picker(ui: &mut Ui, id: &str, value: &mut String, versions: &[String]) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .id(egui::Id::unique((id, "text")))
                .desired_width(110.0)
                .hint_text("1.21.1")
                .margin(egui::Margin::symmetric(10, 8)),
        );
        if !versions.is_empty() {
            egui::ComboBox::from_id_salt(id)
                .selected_text("Pick")
                .width(90.0)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for v in versions {
                        ui.selectable_value(value, v.clone(), v);
                    }
                });
        }
    });
}

/// Says so and sends people to the overview when the pack has no version.
pub fn needs_minecraft(app: &mut App) -> bool {
    let missing = app
        .open
        .as_ref()
        .is_some_and(|o| missing_minecraft(&o.pack));
    if missing {
        app.fail(
            "Which Minecraft version?",
            "The pack doesn't say which Minecraft version it's for. Set it on the Overview page, then try again.",
        );
    }
    missing
}

/// Finds the projects and what they need, then shows the review.
pub fn propose_add(app: &mut App, targets: Vec<String>, allow_beta: bool) {
    let Some(open) = app.open.clone() else { return };
    if targets.is_empty() || needs_minecraft(app) {
        return;
    }
    if app.store.offline {
        app.fail(
            "Offline mode is on",
            "Adding needs Modrinth to find the files. Turn offline mode off in Settings.",
        );
        return;
    }
    let count = targets.len();
    app.spawn(
        Slot::Prepare,
        format!("Finding {}", w::n(count, "project")),
        move |ctx| {
            let (pack, a) = looked_up(ctx, &open);
            let mut new = (*pack).clone();
            let mut lines: Vec<Line> = Vec::new();
            let (added, _) = resolve(ctx, &mut new, &a, &targets, false, allow_beta, &mut |e| {
                lines.push(event_line(e))
            })?;
            ctx.net.check_cancel()?;
            Ok((added, new, lines))
        },
        |app, r| match r {
            Ok(((0, _, lines), _)) => review::nothing(app, &lines),
            Ok(((n, new, lines), _)) => {
                let Some(open) = &app.open else { return };
                let title = format!("Add {} to {}", w::n(n, "file"), open.pack.name);
                let r = Review::new(open, title, new, lines);
                app.propose(r);
            }
            Err(e) => app.fail("Couldn't work out what to add", e),
        },
    );
}

fn event_line(e: Event) -> Line {
    match e {
        Event::Picked { query, title, slug } => line(
            Tone::Warn,
            format!(
                "No project is called \"{query}\" on Modrinth. Using the closest search result: {title} ({slug}). Check that it's the right one."
            ),
        ),
        Event::Added {
            title,
            version,
            needed_by,
        } => line(
            Tone::Add,
            match needed_by {
                Some(n) => format!("{title} {version}, needed by {n}"),
                None => format!("{title} {version}"),
            },
        ),
        Event::AlreadyIn(t) => line(Tone::Info, format!("{t} is already in the pack")),
        Event::Note(n) => line(Tone::Info, n),
        Event::NotFound(t) => line(Tone::Warn, format!("{t}: nothing found on Modrinth")),
        Event::Problem(p) => line(Tone::Warn, p),
    }
}

/// Takes care of a finding's button.
pub fn follow(app: &mut App, f: Fix) {
    match f {
        Fix::Add(t) => propose_add(app, vec![t], false),
        Fix::Updates => app.page = Page::Updates,
        Fix::Optimize => app.page = Page::Cleanup,
        Fix::Recommend => app.page = Page::Suggestions,
        Fix::Platform => {
            app.page = Page::Overview;
            overview::edit_platform(app);
        }
        Fix::Check => app.page = Page::Problems,
    }
}

/// One finding, with its fix as a button when there is one.
pub fn finding(ui: &mut Ui, f: &Finding, pack_open: bool) -> Option<Fix> {
    let p = pal(ui);
    let mut hit = None;
    w::card(ui, |ui| {
        ui.horizontal_top(|ui| {
            let (text, c) = match f.severity {
                Severity::Error => ("Problem", p.bad),
                Severity::Warn => ("Warning", p.warn),
                Severity::Info => ("Note", p.text2),
                Severity::Tip => ("Tip", p.ok),
            };
            w::chip(ui, text, c);
            let button = f.fix.as_ref().filter(|_| pack_open).map(|f| match f {
                Fix::Add(_) => "Add it",
                Fix::Updates => "See updates",
                Fix::Optimize => "Go to clean up",
                Fix::Recommend => "See suggestions",
                Fix::Platform => "Change it",
                Fix::Check => "Check the pack",
            });
            let room = if button.is_some() { 150.0 } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - room).max(200.0));
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add(egui::Label::new(w::bold(&f.title, 14.5)).wrap());
                if let Some(d) = &f.detail {
                    w::copyable(ui, d, p.text2);
                }
                if let Some(h) = plain_hint(f) {
                    ui.add(egui::Label::new(RichText::new(h)).wrap());
                }
            });
            if let Some(b) = button {
                w::right_top(ui, |ui| {
                    if w::button(ui, b).clicked() {
                        hit = f.fix.clone();
                    }
                });
            }
        });
    });
    hit
}

/// Hints are written for the command line. Here the ones that name a command
/// become what the button does.
fn plain_hint(f: &Finding) -> Option<String> {
    let h = f.hint.as_ref()?;
    if !h.contains(&format!("{BIN} ")) && !h.contains("--") {
        return Some(h.clone());
    }
    match &f.fix {
        Some(Fix::Add(_)) => Some("Add the missing mod, or remove the one that needs it.".into()),
        Some(Fix::Updates) => Some("Update the mods involved.".into()),
        Some(Fix::Optimize) if f.code == "memory" => Some(
            "Give the game more memory; the Clean up page suggests how much. If it already has plenty, a mod may be leaking memory."
                .into(),
        ),
        Some(Fix::Check) => Some("Check the pack to see the duplicates, and keep the newest.".into()),
        _ => None,
    }
}

/// Core notes mention command line options in places; say it for the window.
pub fn tidy(notes: Vec<String>) -> Vec<String> {
    notes
        .into_iter()
        .map(|n| {
            n.replace(
                "Pass --mc to override.",
                "Change it on the Overview page if that's wrong.",
            )
            .replace(
                "See the README for how to get a key.",
                "Settings says how to get a key.",
            )
        })
        .collect()
}

/// For a page that starts with a button.
pub fn start_card(ui: &mut Ui, text: &str, button: &str, busy: bool) -> bool {
    let mut hit = false;
    w::card(ui, |ui| {
        w::muted(ui, text);
        ui.add_space(4.0);
        if busy {
            w::muted(ui, "Working on it. Progress is in the sidebar.");
        } else {
            hit = w::primary(ui, button).clicked();
        }
    });
    hit
}

/// A project in a list: icon, title, downloads, description, a pick box.
pub struct Project<'a> {
    pub title: &'a str,
    pub sub: String,
    pub text: &'a str,
    pub icon: Option<&'a str>,
    pub link: &'a str,
}

/// Draws it; gives back the new state of the box.
pub fn project(
    images: &mut crate::images::Images,
    ui: &mut Ui,
    p: Project,
    picked: bool,
    have: bool,
) -> bool {
    let mut on = picked;
    w::card(ui, |ui| {
        ui.horizontal_top(|ui| {
            images.icon(ui, 44.0, p.icon, p.title);
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 180.0).max(200.0));
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(w::bold(p.title, 15.0));
                    w::small(ui, p.sub);
                });
                w::muted(ui, packbun_core::report::clip(p.text, 260));
            });
            w::right_top(ui, |ui| {
                if have {
                    w::small(ui, "In the pack");
                } else {
                    ui.checkbox(&mut on, "Add");
                }
                if w::quiet(ui, "Page").on_hover_text(p.link).clicked() {
                    crate::files::open_link(p.link);
                }
            });
        });
    });
    on
}

/// The bar with everything picked so far, shared by Suggestions and Search.
pub fn picked_bar(app: &mut App, ui: &mut Ui) {
    if app.view.picked.is_empty() {
        return;
    }
    let names: Vec<&str> = app.view.picked.values().map(|s| s.as_str()).collect();
    let names = packbun_core::report::clip(&names.join(", "), 70);
    let (mut add, mut clear) = (false, false);
    let busy = app.busy(Slot::Prepare);
    w::action_bar(ui, "picked", |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            add = w::primary(ui, &format!("Add {}", app.view.picked.len())).clicked();
        });
        clear = w::button(ui, "Clear").clicked();
        w::muted(ui, names);
    });
    if clear {
        app.view.picked.clear();
    }
    if add {
        let targets = app.view.picked.keys().cloned().collect();
        propose_add(app, targets, false);
    }
}

/// CurseForge needs a key; pages that care say so in one line.
pub fn curseforge_key() -> bool {
    std::env::var("CURSEFORGE_API_KEY").is_ok_and(|k| !k.trim().is_empty())
}

pub fn no_key_text() -> String {
    format!(
        "No CurseForge API key is set, so {NAME} can't look anything up there. Settings says how to get one."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_for_the_window_have_no_commands() {
        let f = Finding::new(Severity::Error, "missing-dependency", "x")
            .hint(format!("{BIN} add pack sodium"))
            .fix(Fix::Add("sodium".into()));
        assert!(!plain_hint(&f).unwrap().contains(BIN));
        let f = Finding::new(Severity::Tip, "x", "x").hint("--apply removes them.");
        assert_eq!(plain_hint(&f), None);
        let f = Finding::new(Severity::Warn, "x", "x").hint("Keep one.");
        assert_eq!(plain_hint(&f).as_deref(), Some("Keep one."));
        assert_eq!(
            tidy(vec![packbun_core::curseforge::NO_KEY.to_string()])[0],
            "CURSEFORGE_API_KEY is not set, so CurseForge lookups are skipped. Settings says how to get a key."
        );
    }
}
