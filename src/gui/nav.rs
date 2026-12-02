//! The sidebar: pages, the open pack, and what's running.

use crate::app::App;
use crate::glyphs::{self, Glyph};
use crate::theme::pal;
use crate::widgets::bold;
use eframe::egui::{self, Align2, FontId, RichText, Role, Sense, Ui, WidgetInfo, vec2};
use packbun_core::brand;
use packbun_core::report::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Home,
    Installed,
    Overview,
    Mods,
    Problems,
    Updates,
    Suggestions,
    Cleanup,
    Upgrade,
    Add,
    Convert,
    Server,
    Install,
    Compare,
    Crash,
    Identify,
    Settings,
}

impl Page {
    pub fn needs_pack(self) -> bool {
        !matches!(
            self,
            Page::Home
                | Page::Installed
                | Page::Compare
                | Page::Crash
                | Page::Identify
                | Page::Settings
        )
    }

    fn label(self) -> (&'static str, &'static Glyph) {
        match self {
            Page::Home => ("Packs", &glyphs::HOME),
            Page::Installed => ("Installed packs", &glyphs::CHEST),
            Page::Overview => ("Overview", &glyphs::CARD),
            Page::Mods => ("Mods and files", &glyphs::BLOCKS),
            Page::Problems => ("Problems", &glyphs::ALERT),
            Page::Updates => ("Updates", &glyphs::UP),
            Page::Suggestions => ("Suggestions", &glyphs::HEART),
            Page::Cleanup => ("Clean up", &glyphs::BOLT),
            Page::Upgrade => ("Minecraft upgrade", &glyphs::STAIRS),
            Page::Add => ("Search and add", &glyphs::PLUS),
            Page::Convert => ("Convert", &glyphs::SWAP),
            Page::Server => ("Server pack", &glyphs::SERVER),
            Page::Install => ("Install", &glyphs::TRAY),
            Page::Compare => ("Compare packs", &glyphs::PAIR),
            Page::Crash => ("Crash reader", &glyphs::CREEPER),
            Page::Identify => ("Identify jars", &glyphs::LENS),
            Page::Settings => ("Settings", &glyphs::GEAR),
        }
    }
}

/// Where icons, headings and the logo start, from the left of a row.
const EDGE: f32 = 11.0;

fn item(ui: &mut Ui, page: Page, current: Page, enabled: bool, badge: Option<String>) -> bool {
    let p = pal(ui);
    let (text, glyph) = page.label();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), sense);
    let on = page == current;
    let hover = ui
        .ctx()
        .animate_bool(r.id.with("hover"), enabled && r.hovered() && !on);
    let fill = if on {
        p.accent_soft
    } else {
        p.side.lerp_to_gamma(p.surface3, hover)
    };
    ui.painter().rect_filled(rect, 7.0, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect,
            7.0,
            egui::Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if on {
        p.accent_ink
    } else if enabled {
        p.text
    } else {
        p.text3.gamma_multiply(0.6)
    };
    let g =
        egui::Rect::from_center_size(rect.left_center() + vec2(EDGE + 8.0, 0.0), vec2(16.0, 16.0));
    glyphs::paint(ui, g, 16.0, glyph, color);
    let font = if on {
        FontId::new(14.5, crate::fonts::bold())
    } else {
        FontId::proportional(14.5)
    };
    ui.painter().text(
        rect.left_center() + vec2(EDGE + 26.0, 0.0),
        Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
    if let Some(b) = &badge {
        ui.painter().text(
            rect.right_center() - vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            b,
            FontId::new(12.5, crate::fonts::bold()),
            if on { p.accent_ink } else { p.text2 },
        );
    }
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, text));
    if enabled {
        r.clicked()
    } else {
        r.on_hover_text("Open a pack first");
        false
    }
}

impl App {
    fn badge(&self, page: Page) -> Option<String> {
        let some = |n: usize| (n > 0).then(|| n.to_string());
        match page {
            Page::Mods => self.open.as_ref().and_then(|o| some(o.rows.len())),
            Page::Problems => self.view.check.done().and_then(|c| {
                some(
                    c.findings
                        .iter()
                        .filter(|f| f.severity <= Severity::Warn)
                        .count(),
                )
            }),
            Page::Updates => self.view.updates.done().and_then(|u| some(u.list.len())),
            _ => None,
        }
    }

    pub fn sidebar(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.add_space(EDGE);
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(40.0, 40.0)));
            ui.label(bold(brand::NAME, 19.0));
        });
        ui.add_space(8.0);
        if !self.jobs.is_empty() {
            egui::Panel::bottom("running")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin {
                    left: 0,
                    right: 0,
                    top: 8,
                    bottom: 10,
                }))
                .show(ui, |ui| self.running(ui));
        }
        egui::ScrollArea::vertical()
            .id_salt("nav")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut go = None;
                let mut group = |ui: &mut Ui, head: &str, pages: &[Page]| {
                    if !head.is_empty() {
                        ui.add_space(9.0);
                        ui.horizontal(|ui| {
                            ui.add_space(EDGE);
                            ui.label(RichText::new(head).size(12.5).color(p.text3));
                        });
                    }
                    for &page in pages {
                        let enabled = !page.needs_pack() || self.open.is_some();
                        if item(ui, page, self.page, enabled, self.badge(page)) {
                            go = Some(page);
                        }
                    }
                };
                group(ui, "", &[Page::Home, Page::Installed]);
                let name = self
                    .open
                    .as_ref()
                    .map(|o| {
                        let tag = if o.original.is_some() { " (copy)" } else { "" };
                        let name: String = o.pack.name.chars().take(22).collect();
                        format!("{name}{tag}")
                    })
                    .unwrap_or_else(|| "No pack open".into());
                group(
                    ui,
                    &name,
                    &[
                        Page::Overview,
                        Page::Mods,
                        Page::Problems,
                        Page::Updates,
                        Page::Suggestions,
                        Page::Cleanup,
                        Page::Upgrade,
                        Page::Add,
                    ],
                );
                group(
                    ui,
                    "Make something from it",
                    &[Page::Convert, Page::Server, Page::Install],
                );
                group(
                    ui,
                    "Tools",
                    &[Page::Compare, Page::Crash, Page::Identify, Page::Settings],
                );
                if let Some(g) = go {
                    self.page = g;
                }
                ui.add_space(8.0);
            });
    }

    /// What's running right now, with a stop button.
    fn running(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        let mut stop = None;
        for j in &self.jobs {
            let step = j.monitor.step();
            egui::Frame::new()
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.horizontal(|ui| {
                        crate::widgets::right(ui, |ui| {
                            let b = egui::Button::new(RichText::new("Stop").size(12.5)).small();
                            if j.monitor.is_cancelled() {
                                ui.label(RichText::new("stopping").size(12.5).color(p.text3));
                            } else if ui.add(b).clicked() {
                                stop = Some(j.monitor.clone());
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(egui::Label::new(bold(&j.title, 13.0)).truncate());
                                },
                            );
                        });
                    });
                    let label = if step.total > 0 {
                        format!(
                            "{} {} of {}",
                            step.label,
                            step.done.min(step.total),
                            step.total
                        )
                    } else {
                        step.label.trim_end_matches('.').to_string()
                    };
                    if !label.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(label).size(12.5).color(p.text2)).wrap(),
                        );
                    }
                    bar(ui, step.done, step.total);
                });
            ui.add_space(4.0);
        }
        if let Some(m) = stop {
            m.cancel();
        }
    }
}

/// Progress in eight blocks, or one block walking along when there's no count.
fn bar(ui: &mut Ui, done: usize, total: usize) {
    const BLOCKS: usize = 14;
    let p = pal(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let step = rect.width() / BLOCKS as f32;
    let lit = |i: usize| {
        if total > 0 {
            i * total < done.min(total) * BLOCKS
        } else {
            let t = ui.input(|i| i.time);
            let at = (t * 8.0) as usize % (BLOCKS + 3);
            i <= at && at < i + 3
        }
    };
    for i in 0..BLOCKS {
        let r = egui::Rect::from_min_size(
            rect.min + vec2(i as f32 * step, 0.0),
            vec2(step - 2.0, rect.height()),
        );
        let c = if lit(i) { p.accent } else { p.surface3 };
        ui.painter().rect_filled(r, 0.0, c);
    }
}
