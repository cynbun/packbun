//! Project icons: downloaded on a few threads, cached on disk, shown as
//! textures. Files without one get a small pixel pattern made from the name.

use crate::theme;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, pos2, vec2};
use packbun_core::net::Net;
use packbun_core::report::Monitor;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

const SIZE: u32 = 72;
const THREADS: usize = 4;

enum State {
    Loading,
    Ready(TextureHandle),
    Failed,
}

pub struct Images {
    map: HashMap<String, State>,
    ask: Sender<String>,
    got: Receiver<(String, Option<ColorImage>)>,
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    r.limits(limits);
    let img = r.decode().ok()?;
    // Small icons are pixel art; keep their pixels sharp.
    let small = img.width() < SIZE && img.height() < SIZE;
    let img = if small {
        img.resize(SIZE, SIZE, image::imageops::FilterType::Nearest)
    } else {
        img.resize(SIZE, SIZE, image::imageops::FilterType::Triangle)
    };
    let rgba = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

impl Images {
    pub fn new(ctx: &egui::Context, offline: bool) -> Images {
        let (ask, todo) = channel::<String>();
        let (send, got) = channel();
        let todo = Arc::new(Mutex::new(todo));
        for _ in 0..THREADS {
            let (todo, send, ctx) = (todo.clone(), send.clone(), ctx.clone());
            std::thread::spawn(move || {
                let net = Net::with_monitor(offline, false, true, Arc::new(Monitor::quiet()));
                loop {
                    let url = match todo.lock() {
                        Ok(t) => t.recv(),
                        Err(_) => return,
                    };
                    let Ok(url) = url else { return };
                    let img = net.download_small(&url).ok().and_then(|b| {
                        // Broken images must not take the thread down.
                        std::panic::catch_unwind(|| decode(&b)).ok().flatten()
                    });
                    if send.send((url, img)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Images {
            map: HashMap::new(),
            ask,
            got,
        }
    }

    /// Takes in what finished downloading. Once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((url, img)) = self.got.try_recv() {
            let s = match img {
                Some(i) => State::Ready(ctx.load_texture(&url, i, TextureOptions::LINEAR)),
                None => State::Failed,
            };
            self.map.insert(url, s);
        }
    }

    fn get(&mut self, url: &str) -> Option<&TextureHandle> {
        if !self.map.contains_key(url) {
            self.map.insert(url.to_string(), State::Loading);
            let _ = self.ask.send(url.to_string());
        }
        match self.map.get(url) {
            Some(State::Ready(t)) => Some(t),
            _ => None,
        }
    }

    /// Draws an icon into `rect`.
    pub fn paint(&mut self, ui: &egui::Ui, rect: egui::Rect, url: Option<&str>, name: &str) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        if let Some(t) = url.filter(|u| !u.is_empty()).and_then(|u| self.get(u)) {
            let full = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let s = t.size_vec2();
            let r = egui::Rect::from_center_size(
                rect.center(),
                s * (rect.width() / s.x.max(s.y)).min(1.0),
            );
            egui::Image::new(t)
                .uv(full)
                .corner_radius(rect.width() * 0.16)
                .paint_at(ui, r);
        } else {
            pattern(ui, rect, name);
        }
    }

    /// Same, as part of a layout.
    pub fn icon(&mut self, ui: &mut egui::Ui, size: f32, url: Option<&str>, name: &str) {
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
        self.paint(ui, rect, url, name);
    }
}

/// 5x5 mirrored pixel pattern in one of a few soft colours.
fn pattern(ui: &egui::Ui, rect: egui::Rect, name: &str) {
    const COLORS: [Color32; 6] = [
        Color32::from_rgb(0xe9, 0x87, 0xa3),
        Color32::from_rgb(0x8f, 0xb9, 0x7c),
        Color32::from_rgb(0x7f, 0xa8, 0xd6),
        Color32::from_rgb(0xd6, 0xa6, 0x62),
        Color32::from_rgb(0xa9, 0x92, 0xd8),
        Color32::from_rgb(0x6d, 0xb8, 0xae),
    ];
    let p = theme::pal(ui);
    let h = name
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
        .rotate_left(23);
    let painter = ui.painter();
    painter.rect_filled(rect, rect.width() * 0.16, p.surface3);
    let col = COLORS[(h % 6) as usize];
    let cell = (rect.width() / 7.0).floor().max(1.0);
    let origin = rect.center() - vec2(cell * 2.5, cell * 2.5);
    for y in 0..5 {
        for x in 0..5 {
            let m = if x > 2 { 4 - x } else { x };
            if (h >> (8 + y * 3 + m)) & 1 == 1 {
                let min = origin + vec2(x as f32 * cell, y as f32 * cell);
                painter.rect_filled(egui::Rect::from_min_size(min, vec2(cell, cell)), 0.0, col);
            }
        }
    }
}
