//! Changing a pack always goes through here: what changes, where it's
//! written, and only then the writing. By default that's a copy.

use crate::app::{App, Open};
use crate::dialogs;
use crate::files::{self, Ask, real, stamp, unused};
use crate::jobs::{STOPPED, Slot};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::{self, RichText, Ui};
use packbun_core::cmd;
use packbun_core::model::{Format, Pack};
use packbun_core::pack::sibling_path;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Add,
    Remove,
    Change,
    Warn,
    Info,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

pub fn line(tone: Tone, text: impl Into<String>) -> Line {
    Line {
        tone,
        text: text.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OutKind {
    /// A file with one of these extensions.
    File(&'static [&'static str]),
    Folder,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OutState {
    Empty,
    /// Can't be used; says why.
    Bad(String),
    New,
    /// Something's there already: how to say it, and what ticking the box means.
    Taken(String, &'static str),
}

/// Looks at a target path without touching it. `keep` are packs that must not
/// be written to: the open one, and the one it was copied from.
pub fn look_at(text: &str, kind: &OutKind, keep: &[&Path]) -> OutState {
    let text = text.trim().trim_matches('"');
    if text.is_empty() {
        return OutState::Empty;
    }
    let p = Path::new(text);
    if !p.is_absolute() {
        return OutState::Bad("Give the full path, or use Browse.".into());
    }
    let full = real(p);
    for s in keep {
        let s = real(s);
        if full == s {
            return OutState::Bad(
                "That's the pack itself, or the one it was copied from. Pick another name.".into(),
            );
        }
        if s.is_dir() && full.starts_with(&s) {
            return OutState::Bad(
                "That's inside the pack's own folder. Pick a place outside it.".into(),
            );
        }
        if *kind == OutKind::Folder && s.is_file() && s.parent() == Some(full.as_path()) {
            return OutState::Bad(
                "That's the folder the pack file is in. Pick a new, empty folder.".into(),
            );
        }
    }
    match kind {
        OutKind::File(exts) => {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !exts.contains(&ext.as_str()) {
                let list: Vec<String> = exts.iter().map(|e| format!(".{e}")).collect();
                return OutState::Bad(format!("The name has to end in {}.", list.join(" or ")));
            }
            if p.is_dir() {
                return OutState::Bad("There's a folder with that name.".into());
            }
            if p.exists() {
                return OutState::Taken("That file already exists.".into(), "Replace it");
            }
        }
        OutKind::Folder => {
            if p.is_file() {
                return OutState::Bad("There's a file with that name.".into());
            }
            let n = std::fs::read_dir(p)
                .map(|d| d.take(1000).count())
                .unwrap_or(0);
            if n > 0 {
                return OutState::Taken(
                    format!(
                        "That folder isn't empty ({}).",
                        if n == 1 {
                            "1 item".into()
                        } else {
                            format!("{n} items")
                        }
                    ),
                    "Write into it anyway. Files with the same name get replaced",
                );
            }
        }
    }
    OutState::New
}

/// A path field with Browse and a check for what's there.
pub struct OutPath {
    pub text: String,
    pub kind: OutKind,
    replace: bool,
    looked: Option<(String, Instant, OutState)>,
    /// Browse puts its answer here.
    picked: Arc<std::sync::Mutex<Option<PathBuf>>>,
}

impl OutPath {
    pub fn new(p: PathBuf, kind: OutKind) -> OutPath {
        OutPath {
            text: p.display().to_string(),
            kind,
            replace: false,
            looked: None,
            picked: Arc::default(),
        }
    }

    pub fn path(&self) -> PathBuf {
        PathBuf::from(self.text.trim().trim_matches('"'))
    }

    /// Draws it; true when the path can be written to. Gives back the
    /// request to open a dialog, if any.
    pub fn ui(&mut self, ui: &mut Ui, keep: &[&Path]) -> (bool, Option<Browse>) {
        if let Ok(mut p) = self.picked.lock()
            && let Some(p) = p.take()
        {
            self.text = p.display().to_string();
            self.replace = false;
        }
        let mut browse = None;
        ui.horizontal(|ui| {
            let field = ui.available_width() - 100.0;
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .desired_width(field)
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            if r.changed() {
                self.replace = false;
            }
            if w::button(ui, "Browse").clicked() {
                browse = Some(Browse {
                    current: self.path(),
                    kind: self.kind.clone(),
                    to: self.picked.clone(),
                });
            }
        });
        // The disk is only asked when the text changes, or now and then.
        let fresh = self
            .looked
            .as_ref()
            .is_some_and(|(t, at, _)| *t == self.text && at.elapsed() < Duration::from_millis(800));
        if !fresh {
            let s = look_at(&self.text, &self.kind, keep);
            self.looked = Some((self.text.clone(), Instant::now(), s));
        }
        let p = pal(ui);
        let ok = match self.looked.as_ref().map(|l| &l.2) {
            Some(OutState::New) => {
                let p = self.path();
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                let dir = p.parent().unwrap_or(Path::new(""));
                w::small(
                    ui,
                    format!(
                        "Creates {name} in {}{}",
                        w::short_path(dir, 70),
                        if dir.exists() { "" } else { " (a new folder)" }
                    ),
                );
                true
            }
            Some(OutState::Taken(what, tick)) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(what).color(p.warn));
                    ui.checkbox(&mut self.replace, *tick);
                });
                self.replace
            }
            Some(OutState::Bad(why)) => {
                ui.label(RichText::new(why).color(p.bad));
                false
            }
            _ => {
                w::small(ui, "Choose where to write it.");
                false
            }
        };
        (ok, browse)
    }
}

pub struct Browse {
    current: PathBuf,
    kind: OutKind,
    to: Arc<std::sync::Mutex<Option<PathBuf>>>,
}

impl App {
    pub fn browse(&mut self, b: Browse) {
        let dir = b
            .current
            .ancestors()
            .skip(1)
            .find(|d| d.is_dir())
            .map(Path::to_path_buf);
        let name = b
            .current
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = b.kind == OutKind::Folder;
        let ask = match b.kind {
            OutKind::Folder => Ask::Folder,
            OutKind::File(exts) => {
                Ask::Save(name.clone(), "File", exts.first().copied().unwrap_or(""))
            }
        };
        self.ask(ask, dir.as_deref(), move |_, v| {
            let Some(mut p) = v.into_iter().next() else {
                return;
            };
            // Picking a full folder means "in there": suggest a new one inside.
            if folder && std::fs::read_dir(&p).is_ok_and(|mut d| d.next().is_some()) {
                p = unused(p.join(&name));
            }
            if let Ok(mut t) = b.to.lock() {
                *t = Some(p);
            }
        });
    }
}

/// A finished change waiting for a yes.
pub struct Review {
    title: String,
    lines: Vec<Line>,
    pack: Arc<Pack>,
    source: PathBuf,
    /// The pack this all started from, when `source` is already a copy.
    original: Option<PathBuf>,
    in_place: bool,
    /// The file as it was when it was opened.
    stamp: files::Stamp,
    /// Unpacked pack sources can't be changed in place.
    can_in_place: bool,
    backup: bool,
    out: OutPath,
    error: Option<String>,
}

pub fn ext_of(f: Format) -> &'static [&'static str] {
    match f {
        Format::Modrinth => &["mrpack"],
        Format::CurseForge => &["zip"],
        Format::Folder => &[],
    }
}

impl Review {
    pub fn new(open: &Open, title: impl Into<String>, pack: Pack, lines: Vec<Line>) -> Review {
        let kind = match pack.format {
            Format::Folder => OutKind::Folder,
            f => OutKind::File(ext_of(f)),
        };
        // sibling_path cuts at the last dot, which eats version numbers of folders.
        let copy = match pack.format {
            Format::Folder => {
                let name = open
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "pack".into());
                open.path.with_file_name(format!("{name}-edited"))
            }
            f => sibling_path(&open.path, "edited", f),
        };
        let mut lines = lines;
        let platform = pack.platform();
        if pack.format != Format::Folder && platform != open.platform {
            if pack.loader_version.is_empty() && pack.loader != packbun_core::model::Loader::Vanilla
            {
                lines.insert(
                    0,
                    line(
                        Tone::Warn,
                        format!(
                            "No {} version is set, and launchers need one. Set it on the Overview page first.",
                            pack.loader
                        ),
                    ),
                );
            }
            lines.insert(
                0,
                line(
                    Tone::Change,
                    format!("Runs on: {} → {platform}", open.platform),
                ),
            );
        }
        Review {
            stamp: open.stamp,
            title: title.into(),
            lines,
            source: open.path.clone(),
            original: open.original.clone(),
            in_place: open.original.is_some(),
            can_in_place: !(open.path.is_dir() && pack.format != Format::Folder),
            backup: true,
            out: OutPath::new(unused(copy), kind),
            pack: Arc::new(pack),
            error: None,
        }
    }
}

enum Answer {
    Write,
    Cancel,
    Browse(Browse),
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(r) = &mut app.review else { return };
    let mut answer = None;
    let closed = dialogs::modal(ctx, "review", 620.0, |ui| {
        let p = pal(ui);
        ui.label(w::bold(&r.title, 20.0));
        ui.add_space(2.0);
        let h = (ui.ctx().content_rect().height() - 430.0).clamp(90.0, 330.0);
        egui::Frame::new()
            .fill(p.surface2)
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        for l in &r.lines {
                            let (mark, c) = match l.tone {
                                Tone::Add => ("+", p.ok),
                                Tone::Remove => ("−", p.bad),
                                Tone::Change => ("→", p.accent_ink),
                                Tone::Warn => ("!", p.warn),
                                Tone::Info => ("", p.text2),
                            };
                            ui.horizontal_top(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(12.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    mark,
                                    egui::FontId::new(14.5, crate::fonts::bold()),
                                    c,
                                );
                                let text = if matches!(l.tone, Tone::Warn | Tone::Info) {
                                    RichText::new(&l.text).color(c)
                                } else {
                                    RichText::new(&l.text)
                                };
                                ui.add(egui::Label::new(text).wrap());
                            });
                        }
                    });
            });
        ui.add_space(6.0);
        ui.label(w::bold("Where should it go?", 15.0));
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let is_copy = r.original.is_some();
        let this = name(&r.source);
        let (keep, change) = if is_copy {
            (
                "Make another copy",
                if r.pack.format == Format::Folder {
                    "Update your working copy of the instance".to_string()
                } else {
                    format!("Update your working copy, {this}")
                },
            )
        } else {
            (
                "Make a copy (recommended)",
                if r.pack.format == Format::Folder {
                    "Change the instance itself".to_string()
                } else {
                    format!("Change {this} itself")
                },
            )
        };
        if is_copy {
            ui.radio_value(&mut r.in_place, true, &change);
            ui.radio_value(&mut r.in_place, false, keep);
        } else {
            ui.radio_value(&mut r.in_place, false, keep);
            if r.can_in_place {
                ui.radio_value(&mut r.in_place, true, &change);
            }
        }
        let folder = r.pack.format == Format::Folder;
        let mut ok = true;
        if r.in_place {
            if folder {
                w::small(
                    ui,
                    "Files marked − and old versions are deleted from the instance folder, and new ones are written there. Anything added since you opened it stays. Close the game first.",
                );
            } else if !is_copy {
                ui.checkbox(&mut r.backup, "Keep a backup of the old file next to it");
            }
            w::small(ui, format!("Writes to {}", r.source.display()));
            if let Some(o) = &r.original {
                w::small(ui, format!("The original isn't touched: {}", o.display()));
            }
        } else {
            let mut keep: Vec<&Path> = vec![&r.source];
            keep.extend(r.original.as_deref());
            let (o, b) = r.out.ui(ui, &keep);
            ok = o;
            if let Some(b) = b {
                answer = Some(Answer::Browse(b));
            }
            let first = r.original.as_ref().unwrap_or(&r.source);
            w::small(
                ui,
                format!(
                    "{} stays exactly as it is. {} keeps working on the copy after this.{}",
                    if folder {
                        "The original instance".to_string()
                    } else {
                        name(first)
                    },
                    packbun_core::brand::NAME,
                    if folder {
                        " The copy gets the mods, packs and configs, not worlds, logs or screenshots. Prism and MultiMC list it by themselves; other launchers need it imported."
                    } else {
                        ""
                    }
                ),
            );
        }
        if let Some(e) = &r.error {
            w::failed(ui, "That didn't work", e);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            w::right(ui, |ui| {
                ui.add_enabled_ui(ok, |ui| {
                    let overwrite = r.in_place && !is_copy;
                    let hit = if overwrite {
                        w::danger(ui, "Change the original").clicked()
                    } else if r.in_place {
                        w::primary(ui, "Update the copy").clicked()
                    } else {
                        w::primary(ui, "Write the copy").clicked()
                    };
                    if hit {
                        answer = Some(Answer::Write);
                    }
                });
                if w::button(ui, "Cancel").clicked() {
                    answer = Some(Answer::Cancel);
                }
            });
        });
    });
    match answer {
        Some(Answer::Write) => write(app),
        Some(Answer::Cancel) => app.review = None,
        Some(Answer::Browse(b)) => app.browse(b),
        None if closed => app.review = None,
        None => {}
    }
}

fn write(app: &mut App) {
    if app.busy(Slot::Write) {
        app.toast_bad("Something is still being written. Wait for it or stop it first.");
        return;
    }
    let Some(mut r) = app.review.take() else {
        return;
    };
    r.error = None;
    let (pack, source, in_place) = (r.pack.clone(), r.source.clone(), r.in_place);
    let out = if in_place {
        source.clone()
    } else {
        r.out.path()
    };
    let backup = (in_place && r.original.is_none() && r.backup && source.is_file())
        .then(|| unused(sibling_path(&source, "backup", pack.format)));
    let original = if in_place {
        r.original.clone()
    } else {
        Some(r.original.clone().unwrap_or(source.clone()))
    };
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let target = out.clone();
    let opened = r.stamp;
    app.spawn(
        Slot::Write,
        format!("Writing {name}"),
        move |ctx| {
            ctx.net.monitor.hint("getting files ready");
            if in_place && source.is_file() && stamp(&source) != opened {
                anyhow::bail!(
                    "{} was changed by something else since it was opened here. Open it again, or write a copy instead.",
                    source.display()
                );
            }
            if let Some(b) = &backup {
                std::fs::copy(&source, b)
                    .map_err(|e| anyhow::anyhow!("can't write the backup {}: {e}", b.display()))?;
            }
            if pack.format == Format::Folder && !in_place {
                cmd::install::copy_instance(ctx, &pack, &target)?;
                return Ok(());
            }
            cmd::write_pack(ctx, &pack, &target)?;
            Ok(())
        },
        move |app, res| match res {
            Ok(_) => {
                app.toast_wrote(&out);
                // Only move on to the copy when that pack is still the open one.
                let here = app.open.as_ref().is_some_and(|o| o.path == r.source);
                if here && !app.busy(Slot::Open) {
                    app.open_pack(out, original);
                }
            }
            Err(e) => {
                if app.open.as_ref().is_some_and(|o| o.path == r.source) && app.review.is_none() {
                    r.error = (e != STOPPED).then_some(e);
                    app.review = Some(r);
                } else {
                    app.write_failed(&format!("Couldn't write {name}"), e);
                }
            }
        },
    );
}

impl App {
    /// Shows a prepared change, unless another one is being looked at.
    pub fn propose(&mut self, r: Review) {
        self.drop_job(Slot::Prepare);
        if self.review.is_none() {
            self.review = Some(r);
        }
    }
}

/// Nothing to write, but worth telling.
pub fn nothing(app: &mut App, lines: &[Line]) {
    let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    app.fail("Nothing to change", text.join("\n"));
}

/// Kept here so pages can offer "open the result".
pub fn wrote_row(ui: &mut Ui, path: &Path) -> bool {
    let mut open = false;
    ui.horizontal_wrapped(|ui| {
        let c = pal(ui).text2;
        w::copyable(ui, path.display().to_string(), c);
    });
    ui.horizontal(|ui| {
        if w::button(ui, "Show in folder").clicked() {
            files::show_in_folder(path);
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if ext == "mrpack" && w::button(ui, "Open it here").clicked() {
            open = true;
        }
    });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_checked_before_writing() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.mrpack");
        std::fs::write(&src, b"x").unwrap();
        // The pack the open one was copied from is off limits too.
        let src2 = d.path().join("first.mrpack");
        std::fs::write(&src2, b"x").unwrap();
        let file = OutKind::File(&["mrpack"]);
        let at = |p: &Path, k: &OutKind| look_at(&p.display().to_string(), k, &[&src, &src2]);
        assert!(matches!(at(&src, &file), OutState::Bad(_)));
        assert!(matches!(at(&src2, &file), OutState::Bad(_)));
        assert_eq!(at(&d.path().join("b.mrpack"), &file), OutState::New);
        assert!(matches!(
            at(&d.path().join("b.zip"), &file),
            OutState::Bad(_)
        ));
        std::fs::write(d.path().join("c.mrpack"), b"x").unwrap();
        assert!(matches!(
            at(&d.path().join("c.mrpack"), &file),
            OutState::Taken(..)
        ));
        assert_eq!(look_at("", &file, &[]), OutState::Empty);
        assert!(matches!(look_at("b.mrpack", &file, &[]), OutState::Bad(_)));
        let folder = OutKind::Folder;
        assert!(matches!(at(d.path(), &folder), OutState::Bad(_)));
        assert_eq!(at(&d.path().join("new"), &folder), OutState::New);
        let full = d.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("x"), b"x").unwrap();
        assert!(matches!(at(&full, &folder), OutState::Taken(..)));
        // Inside an instance folder.
        let inside = full.join("sub").join("deeper");
        let s = look_at(&inside.display().to_string(), &folder, &[&full]);
        assert!(matches!(s, OutState::Bad(_)));
    }
}
