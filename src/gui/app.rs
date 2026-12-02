//! Window state and the main loop.

use crate::images::Images;
use crate::jobs::{Apply, Job, Mailbox, Outcome, Slot};
use crate::nav::Page;
use crate::review::Review;
use crate::store::{Look, Recent, Store};
use crate::theme::{self, pal};
use crate::{dialogs, files, pages, widgets as w};
use eframe::egui::{self, Frame, Margin, RichText, vec2};
use packbun_core::analyze::{Analysis, Ctx, Want, analyze};
use packbun_core::model::{Format, Kind, Loader, Pack};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Result of a background task, as a page sees it.
#[derive(Default)]
pub enum Load<T> {
    #[default]
    Not,
    Done(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn done(&self) -> Option<&T> {
        match self {
            Load::Done(t) => Some(t),
            _ => None,
        }
    }
    pub fn set(&mut self, r: Outcome<T>) {
        *self = match r {
            Ok((t, _)) => Load::Done(t),
            Err(e) => Load::Failed(e),
        };
    }
}

/// One line in the mod list.
pub struct Row {
    pub index: usize,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    /// client, server or both
    pub side: &'static str,
    pub file: String,
    pub size: Option<u64>,
    pub icon: Option<String>,
    pub page: Option<String>,
    pub tags: Vec<&'static str>,
    /// Lower case name, file and ids, for the search box.
    pub find: String,
}

/// The pack that's open. Cheap to clone.
#[derive(Clone)]
pub struct Open {
    pub path: PathBuf,
    /// Set when `path` is a copy made here.
    pub original: Option<PathBuf>,
    pub pack: Arc<Pack>,
    /// None until the lookups are done (or when they were stopped).
    pub analysis: Option<Arc<Analysis>>,
    pub rows: Arc<Vec<Row>>,
    pub notes: Arc<Vec<String>>,
    /// What the file itself says it runs on.
    pub platform: String,
    pub stamp: files::Stamp,
}

impl Open {
    fn new(path: PathBuf, original: Option<PathBuf>, pack: Pack, stamp: files::Stamp) -> Open {
        let mut o = Open {
            path,
            original,
            platform: pack.platform(),
            stamp,
            pack: Arc::new(pack),
            analysis: None,
            rows: Arc::default(),
            notes: Arc::default(),
        };
        o.rows = Arc::new(rows(&o.pack, None));
        o
    }
}

fn rows(pack: &Pack, a: Option<&Analysis>) -> Vec<Row> {
    let mut v: Vec<Row> = pack
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let name = match a {
                Some(a) => a.name(pack, i),
                None => packbun_core::analyze::display_file_name(e),
            };
            let client = a.map_or(e.env.client_only(), |a| a.client_only(pack, i));
            let mut tags = Vec::new();
            for (on, t) in [
                (e.is_disabled(), "disabled"),
                (e.optional, "optional"),
                (e.bytes.is_some(), "bundled"),
                (e.unresolved, "id only"),
            ] {
                if on {
                    tags.push(t);
                }
            }
            let ids = a.map(|a| a.ids(pack, i).join(" ")).unwrap_or_default();
            Row {
                index: i,
                find: format!("{name} {} {ids}", e.file_name()).to_lowercase(),
                version: a.map(|a| a.version(pack, i)).unwrap_or_default(),
                kind: e.kind,
                side: if client {
                    "client"
                } else if e.env.server_only() {
                    "server"
                } else {
                    "both"
                },
                file: e.file_name().to_string(),
                size: e.size,
                icon: a.and_then(|a| a.icon(i)),
                page: e.page.clone().filter(|p| !p.is_empty()),
                tags,
                name,
            }
        })
        .collect();
    v.sort_by_cached_key(|r| (r.kind, r.name.to_lowercase()));
    v
}

pub struct Toast {
    text: String,
    bad: bool,
    path: Option<PathBuf>,
    until: Instant,
}

/// A message that has to be read.
pub struct Problem {
    pub title: String,
    pub text: String,
}

pub struct App {
    pub store: Store,
    saved: Store,
    pub page: Page,
    pub open: Option<Open>,
    /// Page state that belongs to the open pack.
    pub view: pages::View,
    /// Page state that doesn't.
    pub tools: pages::Tools,
    pub review: Option<Review>,
    pub problem: Option<Problem>,
    pub new_pack: Option<dialogs::NewPack>,
    pub images: Images,
    pub logo: egui::TextureHandle,
    pub jobs: Vec<Job>,
    pub next_job: u64,
    pub mail: Mailbox,
    inbox: Receiver<Apply>,
    toasts: Vec<Toast>,
    pub window: Option<Arc<dyn raw_handles::Window>>,
    pub dialog_open: bool,
    /// Closing was asked for while something is being written.
    closing: bool,
    really_close: bool,
    #[cfg(feature = "drive")]
    drive: crate::drive::Drive,
}

/// What file dialogs need to know about the window.
pub mod raw_handles {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    pub trait Window: HasWindowHandle + HasDisplayHandle + Send + Sync {}
    impl<T: HasWindowHandle + HasDisplayHandle + Send + Sync> Window for T {}
}

/// A pack with everything looked up, reusing what's there.
pub fn looked_up(ctx: &Ctx, open: &Open) -> (Arc<Pack>, Arc<Analysis>) {
    match &open.analysis {
        Some(a) => (open.pack.clone(), a.clone()),
        None => {
            let mut p = (*open.pack).clone();
            let a = analyze(ctx, &mut p, &Want::lookups());
            (Arc::new(p), Arc::new(a))
        }
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> App {
        theme::install(&cc.egui_ctx);
        let store = Store::load();
        let (tx, inbox) = channel();
        // The icon is a 20x20 grid at 12 pixels a cell, 8 pixels in.
        let logo = image::load_from_memory(include_bytes!("../../assets/icon.png"))
            .map(|i| {
                let i = i.to_rgba8();
                let small = image::RgbaImage::from_fn(20, 20, |x, y| {
                    *i.get_pixel(8 + x * 12 + 6, 8 + y * 12 + 6)
                });
                egui::ColorImage::from_rgba_unmultiplied([20, 20], small.as_raw())
            })
            .unwrap_or_default();
        let mut app = App {
            images: Images::new(&cc.egui_ctx, store.offline),
            logo: cc
                .egui_ctx
                .load_texture("logo", logo, egui::TextureOptions::NEAREST),
            saved: store.clone(),
            store,
            page: Page::Home,
            open: None,
            view: Default::default(),
            tools: Default::default(),
            review: None,
            problem: None,
            new_pack: None,
            jobs: vec![],
            next_job: 0,
            mail: Mailbox {
                tx,
                ctx: cc.egui_ctx.clone(),
            },
            inbox,
            toasts: vec![],
            window: cc
                .winit_window()
                .map(|w| w.clone() as Arc<dyn raw_handles::Window>),
            dialog_open: false,
            closing: false,
            really_close: false,
            #[cfg(feature = "drive")]
            drive: Default::default(),
        };
        app.apply_look(&cc.egui_ctx);
        if let Some(p) = open {
            let p = std::path::absolute(&p).unwrap_or(p);
            app.open_pack(p, None);
        }
        app
    }

    pub fn apply_look(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.store.look {
            Look::System => egui::ThemePreference::System,
            Look::Light => egui::ThemePreference::Light,
            Look::Dark => egui::ThemePreference::Dark,
        });
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false, None, 5);
    }
    pub fn toast_bad(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true, None, 8);
    }
    /// "Wrote X", with a button to show it.
    pub fn toast_wrote(&mut self, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.push_toast(format!("Wrote {name}"), false, Some(path.into()), 10);
    }
    fn push_toast(&mut self, text: String, bad: bool, path: Option<PathBuf>, secs: u64) {
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            text,
            bad,
            path,
            until: Instant::now() + Duration::from_secs(secs),
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    pub fn fail(&mut self, title: impl Into<String>, text: impl Into<String>) {
        self.problem = Some(Problem {
            title: title.into(),
            text: text.into(),
        });
    }

    /// Reads a pack in the background and shows it. `original` is set for
    /// copies made here.
    pub fn open_pack(&mut self, path: PathBuf, original: Option<PathBuf>) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let p = path.clone();
        self.spawn(
            Slot::Open,
            format!("Opening {name}"),
            move |_| {
                let stamp = files::stamp(&p);
                let pack = packbun_core::pack::read(&p)?;
                if pack.format == Format::Folder
                    && pack.entries.is_empty()
                    && pack.overrides.is_empty()
                    && pack.minecraft.is_empty()
                {
                    anyhow::bail!(
                        "{} doesn't look like a Minecraft instance: there's no mods, config or resourcepacks folder in it.\n\nPick the instance's own folder, the one with mods/ or .minecraft/ inside.",
                        p.display()
                    );
                }
                Ok((pack, stamp))
            },
            move |app, r| match r {
                Ok(((pack, stamp), _)) => app.show_pack(path, original, pack, stamp),
                Err(e) => app.fail("Couldn't open this", e),
            },
        );
    }

    fn show_pack(
        &mut self,
        path: PathBuf,
        original: Option<PathBuf>,
        pack: Pack,
        stamp: files::Stamp,
    ) {
        if self.review.is_some() || self.busy(Slot::Prepare) {
            self.toast_bad(
                "The pack changed, so the change you were preparing is gone. Pick it again.",
            );
        }
        self.stop_pack_jobs();
        let same = self
            .open
            .as_ref()
            .is_some_and(|o| Some(&o.path) == original.as_ref() || o.path == path);
        self.store.remember(Recent {
            path: path.clone(),
            name: format!("{} {}", pack.name, pack.version).trim().to_string(),
            platform: pack.platform(),
            original,
        });
        let original = self.store.original_of(&path).map(Path::to_path_buf);
        self.review = None;
        let old = std::mem::take(&mut self.view);
        if same {
            // Lists that still fit after an edit; what was added shows as such.
            self.view.suggest = old.suggest;
            self.view.add = old.add;
            self.view.mods = old.mods;
            self.view.mods.picked.clear();
        }
        self.open = Some(Open::new(path, original, pack, stamp));
        // After writing a change, stay on the page; otherwise start at the overview.
        if !same || !self.page.needs_pack() {
            self.page = Page::Overview;
        }
        self.look_up();
    }

    /// Finds names, versions and icons for the open pack.
    pub fn look_up(&mut self) {
        let Some(o) = &self.open else { return };
        let mut pack = (*o.pack).clone();
        let treated = pack.platform() != o.platform;
        self.spawn(
            Slot::Names,
            "Looking up mods",
            move |ctx| {
                if treated && pack.loader_version.is_empty() {
                    // Forge and NeoForge have no lookup; the review says it's missing.
                    if let Ok(v) =
                        packbun_core::cmd::latest_loader_version(ctx, pack.loader, &pack.minecraft)
                    {
                        pack.loader_version = v;
                    }
                }
                let a = analyze(ctx, &mut pack, &Want::lookups());
                ctx.net.check_cancel()?;
                Ok((pack, a))
            },
            |app, r| match r {
                Ok(((pack, a), notes)) => app.set_analysis(Arc::new(pack), Arc::new(a), notes),
                Err(e) => app.toast_bad(format!("Looking up the mods failed: {e}")),
            },
        );
    }

    pub fn set_analysis(&mut self, pack: Arc<Pack>, a: Arc<Analysis>, notes: Vec<String>) {
        if let Some(o) = &mut self.open {
            o.rows = Arc::new(rows(&pack, Some(&a)));
            o.pack = pack;
            o.analysis = Some(a);
            o.notes = Arc::new(notes);
        }
    }

    /// For packs that don't say what they run on (or to try another version).
    pub fn set_platform(&mut self, mc: &str, loader: Loader, loader_version: &str) {
        let Some(o) = &mut self.open else { return };
        let mut p = (*o.pack).clone();
        p.minecraft = mc.trim().to_string();
        p.loader = loader;
        // Empty means: look up the newest one.
        p.loader_version = loader_version.trim().to_string();
        o.pack = Arc::new(p);
        o.analysis = None;
        self.stop_pack_jobs();
        self.view = Default::default();
        self.look_up();
    }

    fn drops(&mut self, ctx: &egui::Context) {
        if self.modal_open() {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        let Some(first) = dropped.first().cloned() else {
            return;
        };
        let ext = first
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match (self.page, ext.as_str()) {
            (Page::Identify, _) => pages::identify::start(self, dropped),
            (_, "txt" | "log") => {
                self.page = Page::Crash;
                pages::crash::open_log(self, first);
            }
            (_, "jar") => {
                self.page = Page::Identify;
                pages::identify::start(self, dropped);
            }
            (Page::Compare, _) => pages::compare::dropped(self, dropped),
            _ => self.open_pack(first, None),
        }
    }

    fn modal_open(&self) -> bool {
        self.review.is_some()
            || self.problem.is_some()
            || self.new_pack.is_some()
            || self.closing
            || self.dialog_open
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let p = theme::of(ctx);
        let mut close = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for (i, t) in self.toasts.iter().enumerate() {
                    Frame::new()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0, if t.bad { p.bad } else { p.accent }))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_max_width(460.0);
                                ui.add(egui::Label::new(&t.text).wrap());
                                if let Some(path) = &t.path
                                    && w::quiet(ui, "Show in folder").clicked()
                                {
                                    files::show_in_folder(path);
                                }
                                if w::quiet(ui, "Close").clicked() {
                                    close = Some(i);
                                }
                            });
                        });
                }
            });
        if let Some(i) = close {
            self.toasts.remove(i);
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn closing_dialog(&mut self, ctx: &egui::Context) {
        if !self.busy(Slot::Write) {
            self.closing = false;
            self.really_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let mut answer = None;
        let m = dialogs::modal(ctx, "closing", 440.0, |ui| {
            ui.label(w::bold("Still writing files", 19.0));
            w::muted(
                ui,
                "Closing now stops it. A pack file is only replaced once it's complete, but a folder that's being filled stays half done.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                w::right(ui, |ui| {
                    if w::primary(ui, "Keep working").clicked() {
                        answer = Some(false);
                    }
                    if w::danger(ui, "Stop and close").clicked() {
                        answer = Some(true);
                    }
                });
            });
        });
        match answer {
            Some(true) => {
                for j in &self.jobs {
                    j.monitor.cancel();
                }
                self.really_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(false) => self.closing = false,
            None if m => self.closing = false,
            None => {}
        }
    }

    fn save_store(&mut self) {
        if self.store != self.saved {
            self.saved = self.store.clone();
            if let Err(e) = self.store.save() {
                self.toast_bad(format!("Couldn't save the settings: {e:#}"));
            }
        }
    }

    fn drop_hint(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering || self.modal_open() {
            return;
        }
        let p = theme::of(ctx);
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("drop"),
        ));
        painter.rect_filled(rect, 0.0, p.bg.gamma_multiply(0.9));
        painter.rect_stroke(
            rect.shrink(16.0),
            12.0,
            egui::Stroke::new(3.0, p.accent),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            match self.page {
                Page::Identify => "Drop jars here to identify them",
                Page::Compare => "Drop a pack here to compare it",
                _ => "Drop a pack, an instance folder, a crash report or jars",
            },
            egui::FontId::new(22.0, crate::fonts::bold()),
            p.text,
        );
    }

    /// Opens the system's file dialog for a pack.
    pub fn ask_pack(&mut self) {
        self.ask(files::Ask::Pack, None, |app, v| {
            if let Some(p) = v.into_iter().next() {
                app.open_pack(p, None);
            }
        });
    }
}

impl eframe::App for App {
    #[cfg(feature = "drive")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let busy = !self.jobs.is_empty();
        self.drive.feed(ctx, raw, busy);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(f) = self.inbox.try_recv() {
            f(self);
        }
        self.images.poll(&ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && self.busy(Slot::Write)
            && !self.really_close
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
        }
        if !self.modal_open()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O))
        {
            self.ask_pack();
        }
        self.drops(&ctx);
        if !self.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        let p = pal(ui);
        egui::Panel::left(egui::Id::unique("sidebar"))
            .resizable(false)
            .exact_size(228.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin {
                left: 12,
                right: 12,
                top: 14,
                bottom: 0,
            }))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 28,
                right: 16,
                top: 22,
                bottom: 0,
            }))
            .show(ui, |ui| {
                if self.page.needs_pack() && self.open.is_none() {
                    self.page = Page::Home;
                }
                pages::show(self, ui);
            });

        dialogs::show(self, &ctx);
        if self.closing {
            self.closing_dialog(&ctx);
        }
        self.drop_hint(&ctx);
        self.draw_toasts(&ctx);
        self.save_store();
        #[cfg(feature = "drive")]
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        for j in &self.jobs {
            j.monitor.cancel();
        }
        self.save_store();
    }
}

/// "Fabric 0.19.5 on 26.1" in a muted colour.
pub fn platform_text(ui: &egui::Ui, pack: &Pack) -> RichText {
    RichText::new(pack.platform()).color(pal(ui).text2)
}

/// Pages that change the pack get the same warning when it can't work.
pub fn missing_minecraft(pack: &Pack) -> bool {
    pack.minecraft.is_empty()
}

/// Loader names for pickers.
pub const LOADERS: [Loader; 5] = [
    Loader::Fabric,
    Loader::NeoForge,
    Loader::Forge,
    Loader::Quilt,
    Loader::Vanilla,
];
