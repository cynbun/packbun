//! Modrinth to CurseForge and back; folders to either.

use super::server::beside;
use super::{curseforge_key, no_key_text, tidy};
use crate::app::{App, Open};
use crate::jobs::Slot;
use crate::review::{OutKind, OutPath, wrote_row};
use crate::theme::pal;
use crate::widgets as w;
use eframe::egui::Ui;
use packbun_core::cmd::convert::{ConvertReport, to_curseforge, to_modrinth};
use packbun_core::cmd::write_pack;
use packbun_core::model::Format;
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    form: Option<Form>,
    done: Option<(PathBuf, ConvertReport, Vec<String>)>,
}

struct Form {
    to: Format,
    out: OutPath,
    keep_urls: bool,
}

impl Form {
    fn new(o: &Open, to: Format) -> Form {
        let (suffix, ext, kind) = match to {
            Format::CurseForge => ("-curseforge", ".zip", OutKind::File(&["zip"])),
            _ => ("-modrinth", ".mrpack", OutKind::File(&["mrpack"])),
        };
        Form {
            to,
            out: OutPath::new(beside(o, suffix, ext), kind),
            keep_urls: false,
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(o) = app.open.clone() else { return };
    w::title(
        ui,
        "Convert",
        "Writes a new pack file in the other format. The pack you have open isn't touched.",
    );
    let busy = app.busy(Slot::Write);
    let s = &mut app.view.convert;
    let default = if o.pack.format == Format::Modrinth {
        Format::CurseForge
    } else {
        Format::Modrinth
    };
    let mut f = s.form.take().unwrap_or_else(|| Form::new(&o, default));
    let mut browse = None;
    let mut go = false;
    let mut open = None;
    w::scroll(ui, "convert", |ui| {
        w::card(ui, |ui| {
            ui.label(w::bold("Make it a", 15.0));
            let before = f.to;
            let mut to = f.to;
            ui.radio_value(&mut to, Format::Modrinth, "Modrinth pack (.mrpack)");
            ui.radio_value(&mut to, Format::CurseForge, "CurseForge pack (.zip)");
            if to != before {
                f = Form::new(&o, to);
            }
            ui.add_space(4.0);
            match f.to {
                Format::CurseForge => {
                    w::muted(
                        ui,
                        "Files are looked up on CurseForge by fingerprint. What isn't there is copied into the pack.",
                    );
                    if !curseforge_key() {
                        let c = pal(ui).warn;
                        ui.add(
                            eframe::egui::Label::new(
                                eframe::egui::RichText::new(format!(
                                    "{} Every file would be copied into the pack. It works in launchers, but don't upload it like that.",
                                    no_key_text()
                                ))
                                .color(c),
                            )
                            .wrap(),
                        );
                    }
                }
                _ => {
                    w::muted(
                        ui,
                        "Files are matched on Modrinth by hash. The rest is copied into the pack.",
                    );
                    if o.pack.format == Format::CurseForge {
                        ui.checkbox(
                            &mut f.keep_urls,
                            "Keep CurseForge download links (works in launchers, Modrinth won't accept it for upload)",
                        );
                        if !curseforge_key() && o.pack.entries.iter().any(|e| e.unresolved) {
                            let c = pal(ui).warn;
                            ui.label(
                                eframe::egui::RichText::new(
                                    "This CurseForge pack only lists ids, and finding out what they are needs an API key. See Settings.",
                                )
                                .color(c),
                            );
                        }
                    }
                }
            }
            ui.add_space(4.0);
            ui.label("Write to");
            let ok = if busy {
                w::muted(ui, "Writing. Progress is in the sidebar.");
                false
            } else {
                let mut keep = vec![o.path.as_path()];
                keep.extend(o.original.as_deref());
                let (ok, b) = f.out.ui(ui, &keep);
                browse = b;
                ok
            };
            ui.add_enabled_ui(ok && !busy, |ui| {
                go = w::primary(ui, "Convert").clicked();
            });
        });
        if let Some((path, r, notes)) = &s.done {
            w::section(ui, "Done");
            w::card(ui, |ui| {
                if wrote_row(ui, path) {
                    open = Some(path.clone());
                }
                let site = if path.extension().is_some_and(|e| e == "zip") {
                    "CurseForge"
                } else {
                    "Modrinth"
                };
                ui.label(format!("{} linked from {site}", w::n(r.linked, "file")));
                if !r.kept_urls.is_empty() {
                    ui.label(format!(
                        "{} kept their CurseForge link",
                        w::n(r.kept_urls.len(), "file")
                    ));
                }
            });
            if !r.overrides.is_empty() {
                w::card_in(ui, pal(ui).warn, |ui| {
                    ui.label(w::bold(
                        format!("{} copied into the pack", w::n(r.overrides.len(), "file")),
                        15.0,
                    ));
                    w::muted(
                        ui,
                        "Passing on someone's mod inside a pack needs their permission or a licence that allows it. Check these before you publish the pack.",
                    );
                    w::small(ui, r.overrides.join("\n"));
                });
            }
            if !r.dropped.is_empty() {
                w::card_in(ui, pal(ui).bad, |ui| {
                    ui.label(w::bold(
                        format!("{} couldn't be included", w::n(r.dropped.len(), "file")),
                        15.0,
                    ));
                    let c = pal(ui).text2;
                    w::copyable(ui, r.dropped.join("\n"), c);
                });
            }
            w::notes(ui, notes);
        }
    });
    if go {
        start(app, &o, &f);
    }
    app.view.convert.form = Some(f);
    if let Some(b) = browse {
        app.browse(b);
    }
    if let Some(p) = open {
        app.open_pack(p, None);
    }
}

fn start(app: &mut App, o: &Open, f: &Form) {
    let mut pack = (*o.pack).clone();
    let (to, keep, out) = (f.to, f.keep_urls, f.out.path());
    let target = out.clone();
    let from = o.path.clone();
    app.view.convert.done = None;
    app.spawn(
        Slot::Write,
        "Converting",
        move |ctx| {
            let r = match to {
                Format::CurseForge => to_curseforge(ctx, &mut pack)?,
                _ => to_modrinth(ctx, &mut pack, keep)?,
            };
            pack.format = to;
            let (_, notes) = write_pack(ctx, &pack, &target)?;
            Ok((r, notes))
        },
        move |app, r| match r {
            Ok(((report, mut notes), more)) => {
                if app.page != crate::nav::Page::Convert {
                    app.toast_wrote(&out);
                }
                notes.extend(more);
                if app.open.as_ref().is_some_and(|o| o.path == from) {
                    app.view.convert.form = None;
                    app.view.convert.done = Some((out, report, tidy(notes)));
                }
            }
            Err(e) => app.write_failed("Couldn't convert the pack", e),
        },
    );
}
