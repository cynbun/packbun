//! Reads a crash report or log and points at the likely mods. Knows the logs
//! of installed packs, and what the Crash Assistant mod wrote next to them.

use super::installed::ago_text;
use super::{finding, follow, installed};
use crate::app::{App, Load};
use crate::files::{self, Ask};
use crate::jobs::Slot;
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, Ui};
use packbun_core::cmd::crash::{
    Analysis, ClassMap, analyze_text, fetch_shared, read_instance, read_log, shared_logs,
};
use packbun_core::launchers::{LogFile, best_log, game_dir, game_of_log, logs};
use packbun_core::report::size;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct State {
    /// Game folder the logs on the left come from.
    game: Option<PathBuf>,
    logs: Vec<LogFile>,
    /// The file being read, or None for pasted text.
    file: Option<PathBuf>,
    pasted: String,
    no_pack: bool,
    found: Load<Found>,
}

struct Found {
    analysis: Analysis,
    /// Sessions Crash Assistant has on record, and how this one ended.
    assistant: Option<(usize, String)>,
}

/// Shows the logs of an installed pack and reads the one that matters.
pub fn open_instance(app: &mut App, game: PathBuf) {
    app.page = crate::nav::Page::Crash;
    let list = logs(&game);
    let s = &mut app.tools.crash;
    s.file = best_log(&list).map(|l| l.path.clone());
    s.game = Some(game);
    s.logs = list;
    s.pasted.clear();
    s.found = Load::Not;
    if s.file.is_some() {
        start(app);
    } else {
        app.drop_job(Slot::Crash);
    }
}

pub fn open_log(app: &mut App, p: PathBuf) {
    let s = &mut app.tools.crash;
    s.game = game_of_log(&p);
    s.logs = s.game.as_deref().map(logs).unwrap_or_default();
    s.file = Some(p);
    s.pasted.clear();
    start(app);
}

/// The open pack's game folder, when it's an instance.
pub fn open_game(app: &App) -> Option<PathBuf> {
    let o = app.open.as_ref()?;
    o.path.is_dir().then(|| game_dir(&o.path))
}

pub fn show(app: &mut App, ui: &mut Ui) {
    installed::load(app);
    w::title(
        ui,
        "Crash reader",
        "Pick an installed pack, open or drop a log, or paste a report or the mclo.gs links Crash Assistant gives you.",
    );
    let busy = app.busy(Slot::Crash);
    let pack = app.open.as_ref().map(|o| o.pack.name.clone());
    let same_game = {
        let g = open_game(app);
        let mine = app.tools.crash.game.as_deref();
        matches!((&g, mine), (Some(a), Some(b)) if files::same_text(a, b))
    };
    let s = &mut app.tools.crash;
    let (mut ask, mut go, mut fix, mut leave) = (false, false, None, false);
    let (mut choose, mut read, mut open_pack) = (None, None, None);
    w::scroll(ui, "crash", |ui| {
        w::card(ui, |ui| {
            ui.horizontal(|ui| {
                if let Load::Done(list) = &app.tools.installed.found
                    && !list.is_empty()
                {
                    let name = s
                        .game
                        .as_ref()
                        .and_then(|g| list.iter().find(|i| files::same_text(&i.game, g)))
                        .map(|i| i.name.as_str())
                        .unwrap_or("Pick an installed pack");
                    egui::ComboBox::from_id_salt("crashinst")
                        .selected_text(name)
                        .width(250.0)
                        .height(340.0)
                        .show_ui(ui, |ui| {
                            for i in list.iter().filter(|i| i.last_played.is_some()) {
                                let t = format!("{}  ({})", i.name, i.launcher);
                                let on = s.game.as_ref() == Some(&i.game);
                                if ui.selectable_label(on, t).clicked() {
                                    choose = Some(i.game.clone());
                                }
                            }
                        });
                }
                ask = w::button(ui, "Open a log file").clicked();
            });
            if s.game.is_some() {
                leave = log_list(ui, s, &mut read);
            } else {
                if let Some(f) = &s.file {
                    w::small(ui, w::short_path(f, 80)).on_hover_text(f.display().to_string());
                }
                egui::ScrollArea::vertical()
                    .id_salt("paste")
                    .max_height(96.0)
                    .show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::multiline(&mut s.pasted)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Or paste a report or mclo.gs links here")
                                .desired_width(f32::INFINITY)
                                .desired_rows(4),
                        );
                        if r.changed() {
                            s.file = None;
                        }
                    });
                ui.horizontal(|ui| {
                    let ready = !s.pasted.trim().is_empty() || s.file.is_some();
                    ui.add_enabled_ui(ready && !busy, |ui| {
                        go = w::primary(ui, "Read it").clicked();
                    });
                    if let Some(n) = &pack {
                        let mut use_pack = !s.no_pack;
                        let r = ui
                            .checkbox(&mut use_pack, format!("It's from {n}"))
                            .on_hover_text("Matches code in the report to the exact jars of the open pack. Run the problem check first so all jars are here.");
                        if r.changed() {
                            s.no_pack = !use_pack;
                            go = ready;
                        }
                    }
                });
            }
        });
        if busy {
            w::muted(ui, "Reading it.");
        }
        match &s.found {
            Load::Not => {}
            Load::Failed(e) => w::failed(ui, "Couldn't read it", e),
            Load::Done(f) => {
                let can_fix = match &s.game {
                    Some(_) => same_game,
                    None => pack.is_some() && !s.no_pack,
                };
                fix = result(ui, f, can_fix);
                if let Some(g) = s.game.as_ref().filter(|_| !same_game) {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if w::button(ui, "Open this pack").clicked() {
                            open_pack = Some(g.clone());
                        }
                        w::muted(ui, "Then you can check, update and fix it from here.");
                    });
                }
            }
        }
    });
    if ask {
        let start = app.tools.crash.game.clone();
        app.ask(Ask::Log, start.as_deref(), |app, v| {
            if let Some(p) = v.into_iter().next() {
                open_log(app, p);
            }
        });
    }
    if leave {
        app.drop_job(Slot::Crash);
        app.tools.crash = State::default();
    }
    if let Some(g) = choose {
        open_instance(app, g);
    }
    if let Some(p) = read {
        app.tools.crash.file = Some(p);
        go = true;
    }
    if go {
        start(app);
    }
    if let Some(g) = open_pack {
        // Prism keeps its instance files one level above the game folder.
        let dir = match &app.tools.installed.found {
            Load::Done(l) => l.iter().find(|i| i.game == g).map(|i| i.dir.clone()),
            _ => None,
        };
        app.open_pack(dir.unwrap_or(g), None);
    }
    if let Some(f) = fix {
        follow(app, f);
    }
}

fn log_list(ui: &mut Ui, s: &mut State, read: &mut Option<PathBuf>) -> bool {
    let p = pal(ui);
    let mut leave = false;
    if s.logs.is_empty() {
        w::muted(ui, "No logs in this pack yet.");
    }
    egui::ScrollArea::vertical()
        .id_salt("loglist")
        .max_height(170.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for l in &s.logs {
                let name = l
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let on = s.file.as_ref() == Some(&l.path);
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    if ui.selectable_label(on, name).clicked() {
                        *read = Some(l.path.clone());
                    }
                    w::chip(
                        ui,
                        l.kind.label(),
                        if matches!(
                            l.kind,
                            packbun_core::launchers::LogKind::CrashReport
                                | packbun_core::launchers::LogKind::JavaCrash
                        ) {
                            p.bad
                        } else {
                            p.text2
                        },
                    );
                    w::small(ui, format!("{}, {}", ago_text(l.modified), size(l.size)));
                });
            }
        });
    ui.horizontal(|ui| {
        if let Some(g) = &s.game
            && w::button(ui, "Show in folder").clicked()
        {
            files::show_in_folder(s.file.as_deref().unwrap_or(g));
        }
        leave = w::quiet(ui, "Paste a report instead").clicked();
    });
    leave
}

/// CLOSED_WITHOUT_CRASH_AFTER_JOIN -> "closed without crash after join"
fn status_text(s: &str) -> String {
    s.to_lowercase().replace('_', " ")
}

fn result(ui: &mut Ui, f: &Found, can_fix: bool) -> Option<packbun_core::report::Fix> {
    let a = &f.analysis;
    let p = pal(ui);
    let mut fix = None;
    ui.add_space(4.0);
    let facts: Vec<String> = [
        a.minecraft.as_ref().map(|v| format!("Minecraft {v}")),
        a.loader.clone(),
        a.java.as_ref().map(|v| format!("Java {v}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    w::card(ui, |ui| {
        ui.label(w::bold(
            a.description.as_deref().unwrap_or(if a.kind == "log" {
                "Log file"
            } else {
                "Crash report"
            }),
            16.0,
        ));
        if !facts.is_empty() {
            w::muted(ui, facts.join(" · "));
        }
        if let Some((n, status)) = &f.assistant {
            w::text_row(ui, |ui| {
                w::chip(ui, "Crash Assistant", p.accent_ink);
                w::muted(
                    ui,
                    format!(
                        "{} on record. This one: {}.",
                        w::n(*n, "session"),
                        status_text(status)
                    ),
                );
            });
        }
        if let Some(e) = &a.exception {
            w::copyable(ui, e, p.text2);
        }
    });
    if !a.suspects.is_empty() {
        w::section(ui, "Likely involved, most likely first");
        let top = a.suspects[0].score.max(1) as f32;
        w::card(ui, |ui| {
            for s in &a.suspects {
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(64.0, 10.0), egui::Sense::hover());
                    let lit = ((s.score as f32 / top) * 8.0).ceil() as usize;
                    for i in 0..8 {
                        let c = if i < lit { p.accent } else { p.surface3 };
                        let cell = egui::Rect::from_min_size(
                            r.min + egui::vec2(i as f32 * 8.0, 0.0),
                            egui::vec2(6.0, 10.0),
                        );
                        ui.painter().rect_filled(cell, 0.0, c);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(w::bold(&s.name, 14.5));
                        w::small(ui, s.reasons.join("; "));
                    });
                });
            }
            w::small(
                ui,
                "The top name is where the error surfaced, not always the cause. Try updating or removing it first.",
            );
        });
    }
    if !a.findings.is_empty() {
        w::section(ui, "What it says");
        let mut list: Vec<_> = a.findings.iter().collect();
        list.sort_by_key(|f| f.severity);
        for f in list {
            fix = finding(ui, f, can_fix).or(fix.take());
        }
    } else if a.suspects.is_empty() {
        w::card(ui, |ui| {
            w::muted(
                ui,
                "No known crash pattern matched, and nothing in it points at a mod. Share the full log with the pack author or the mod's issue tracker.",
            );
        });
    }
    fix
}

fn start(app: &mut App) {
    // The old result must not sit under a newly picked log.
    app.tools.crash.found = Load::Not;
    let s = &app.tools.crash;
    let (file, pasted, game) = (s.file.clone(), s.pasted.clone(), s.game.clone());
    let pack = app
        .open
        .as_ref()
        .filter(|_| !s.no_pack)
        .map(|o| o.pack.clone());
    let offline = app.store.offline;
    app.spawn(
        Slot::Crash,
        "Reading the report",
        move |ctx| {
            if let (Some(g), Some(f)) = (&game, &file) {
                ctx.net.monitor.hint("matching code to the pack's jars");
                let classes = jars_of(g).unwrap_or_else(ClassMap::empty);
                ctx.net.check_cancel()?;
                let r = read_instance(g, Some(f), classes)?;
                return Ok(Found {
                    analysis: r.analysis,
                    assistant: r.assistant,
                });
            }
            let shared = shared_logs(&pasted);
            let text = match &file {
                Some(f) => read_log(f)?,
                // A few links with some text around them, not a report that mentions one.
                None if !shared.is_empty() && pasted.len() < 6000 => {
                    if offline {
                        anyhow::bail!("Offline mode is on, so shared logs can't be fetched.");
                    }
                    fetch_shared(ctx, &shared)?
                }
                None => pasted,
            };
            let classes = match &pack {
                Some(p) => {
                    ctx.net.monitor.hint("matching code to jars");
                    ClassMap::from_pack(ctx, p)
                }
                None => ClassMap::empty(),
            };
            Ok(Found {
                analysis: analyze_text(&text, &classes),
                assistant: None,
            })
        },
        |app, r| app.tools.crash.found.set(r),
    );
}

/// Package names of every jar in mods/.
fn jars_of(game: &Path) -> Option<ClassMap> {
    Some(ClassMap::from_folder(&game.join("mods")))
}
