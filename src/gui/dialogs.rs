//! Fixed, centred dialogs: messages, the review of a change, a new pack.

use crate::app::{App, LOADERS};
use crate::jobs::{STOPPED, Slot};
use crate::review::{self, OutKind, OutPath};
use crate::theme;
use crate::widgets as w;
use eframe::egui::{self, Frame, Margin, Stroke, Ui};
use packbun_core::cmd;
use packbun_core::model::{Format, Loader};

/// A dialog in the middle of the window. True when it was dismissed (Esc or a
/// click beside it).
pub fn modal(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let p = theme::of(ctx);
    let frame = Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border_strong))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(22, 18));
    egui::Modal::new(egui::Id::unique(id))
        .frame(frame)
        .backdrop_color(egui::Color32::from_black_alpha(130))
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 80.0));
            add(ui);
        })
        .should_close()
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.problem.is_some() {
        problem(app, ctx);
    } else if app.review.is_some() {
        review::show(app, ctx);
    } else if app.new_pack.is_some() {
        new_pack(app, ctx);
    }
}

fn problem(app: &mut App, ctx: &egui::Context) {
    let Some(p) = &app.problem else { return };
    let mut close = false;
    let dismissed = modal(ctx, "problem", 520.0, |ui| {
        ui.label(w::bold(&p.title, 19.0));
        let c = theme::pal(ui).text2;
        egui::ScrollArea::vertical()
            .max_height(340.0)
            .auto_shrink([false, true])
            .show(ui, |ui| w::copyable(ui, &p.text, c));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            w::right(ui, |ui| {
                close = w::primary(ui, "OK").clicked();
                if w::button(ui, "Copy text").clicked() {
                    ui.ctx().copy_text(p.text.clone());
                }
            });
        });
    });
    if close || dismissed {
        app.problem = None;
    }
}

pub struct NewPack {
    name: String,
    mc: String,
    loader: Loader,
    loader_version: String,
    format: Format,
    out: OutPath,
    /// The path follows the name until it's edited by hand.
    auto: String,
    error: Option<String>,
}

impl NewPack {
    pub fn new(app: &App) -> NewPack {
        let mut n = NewPack {
            name: "My pack".into(),
            mc: app
                .tools
                .versions
                .first()
                .cloned()
                .unwrap_or_else(|| "1.21.1".into()),
            loader: Loader::Fabric,
            loader_version: String::new(),
            format: Format::Modrinth,
            out: OutPath::new(Default::default(), OutKind::Folder),
            auto: String::new(),
            error: None,
        };
        n.suggest(app);
        n
    }

    fn suggest(&mut self, app: &App) {
        if self.out.text != self.auto {
            return;
        }
        let dir = app
            .store
            .last_dir
            .clone()
            .filter(|d| d.is_dir())
            .or_else(|| {
                directories::UserDirs::new().and_then(|u| u.document_dir().map(|d| d.to_path_buf()))
            })
            .unwrap_or_default();
        let name = packbun_core::pack::safe_file_name(&self.name);
        let (file, kind) = match self.format {
            Format::Modrinth => (format!("{name}.mrpack"), OutKind::File(&["mrpack"])),
            Format::CurseForge => (format!("{name}.zip"), OutKind::File(&["zip"])),
            Format::Folder => (name, OutKind::Folder),
        };
        self.out = OutPath::new(dir.join(file), kind);
        self.auto = self.out.text.clone();
    }
}

fn new_pack(app: &mut App, ctx: &egui::Context) {
    let Some(mut n) = app.new_pack.take() else {
        return;
    };
    crate::pages::load_versions(app);
    let mut cancel = false;
    let mut create = false;
    let mut browse = None;
    let dismissed = modal(ctx, "new", 540.0, |ui| {
        ui.label(w::bold("New pack", 20.0));
        ui.add_space(4.0);
        let before = (n.name.clone(), n.format);
        egui::Grid::new("newgrid")
            .num_columns(2)
            .spacing([16.0, 10.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut n.name)
                        .desired_width(340.0)
                        .margin(Margin::symmetric(10, 8)),
                );
                ui.end_row();
                ui.label("Minecraft");
                crate::pages::version_picker(ui, "newmc", &mut n.mc, &app.tools.versions);
                ui.end_row();
                ui.label("Loader");
                ui.horizontal(|ui| {
                    for l in LOADERS {
                        ui.selectable_value(&mut n.loader, l, l.to_string());
                    }
                });
                ui.end_row();
                if matches!(n.loader, Loader::Forge | Loader::NeoForge) {
                    ui.label("Loader version");
                    ui.add(
                        egui::TextEdit::singleline(&mut n.loader_version)
                            .hint_text("from the loader's website")
                            .desired_width(340.0)
                            .margin(Margin::symmetric(10, 8)),
                    );
                    ui.end_row();
                }
                ui.label("Kind");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut n.format, Format::Modrinth, "Modrinth .mrpack");
                    ui.selectable_value(&mut n.format, Format::CurseForge, "CurseForge .zip");
                    ui.selectable_value(&mut n.format, Format::Folder, "Instance folder");
                });
                ui.end_row();
            });
        if before != (n.name.clone(), n.format) {
            if before.1 != n.format {
                n.out.text = n.auto.clone();
            }
            n.suggest(app);
        }
        ui.add_space(4.0);
        ui.label("Save to");
        let (ok, b) = n.out.ui(ui, &[]);
        browse = b;
        if matches!(n.loader, Loader::Fabric | Loader::Quilt) {
            w::small(ui, "The newest stable loader is looked up for you.");
        }
        let need = matches!(n.loader, Loader::Forge | Loader::NeoForge)
            && n.loader_version.trim().is_empty();
        if need {
            w::small(
                ui,
                format!(
                    "{} needs its version number, for example 21.1.77.",
                    n.loader
                ),
            );
        }
        if let Some(e) = &n.error {
            w::failed(ui, "That didn't work", e);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            w::right(ui, |ui| {
                let ready = ok && !need && !n.mc.trim().is_empty() && !n.name.trim().is_empty();
                ui.add_enabled_ui(ready, |ui| {
                    create = w::primary(ui, "Create").clicked();
                });
                cancel = w::button(ui, "Cancel").clicked();
            });
        });
    });
    if create && !app.busy(Slot::Write) {
        start_new(app, n);
        return;
    } else if create {
        n.error = Some("Something else is being written. Try again when it's done.".into());
    }
    if !(cancel || dismissed) {
        app.new_pack = Some(n);
    }
    if let Some(b) = browse {
        app.browse(b);
    }
}

fn start_new(app: &mut App, mut n: NewPack) {
    let out = n.out.path();
    let (name, mc, loader, format) = (
        n.name.trim().to_string(),
        n.mc.trim().to_string(),
        n.loader,
        n.format,
    );
    let lv = n.loader_version.trim().to_string();
    let target = out.clone();
    app.spawn(
        Slot::Write,
        format!("Creating {name}"),
        move |ctx| {
            let lv = (!lv.is_empty()).then_some(lv);
            let mut pack = cmd::blank_pack(ctx, &target, Some(name), &mc, loader, lv)?;
            pack.format = format;
            if format == Format::Folder {
                cmd::create_folder(&pack, &target)
            } else {
                cmd::write_pack(ctx, &pack, &target).map(|_| ())
            }
        },
        move |app, r| match r {
            Ok(_) => {
                app.toast_wrote(&out);
                if !app.busy(Slot::Open) {
                    app.open_pack(out, None);
                }
            }
            Err(e) => {
                n.error = (e != STOPPED).then_some(e);
                app.new_pack = Some(n);
            }
        },
    );
}
