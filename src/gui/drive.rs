//! Development only (feature `drive`): runs the window from a script, so
//! pages can be clicked through and photographed without the real mouse or
//! keyboard. Put commands in `$PACKBUN_DRIVE/cmd.txt`, one per line:
//!
//! ```text
//! click 120 300        press the left button there (points)
//! move 120 300         move the pointer
//! scroll 600 400 -300  scroll at a place
//! type hello           text for the focused field
//! key Escape           one key (Ctrl+ in front for the command key)
//! drop C:\x.mrpack     drop a file
//! size 900 560         resize the window
//! idle                 wait until no task is running
//! wait 500             milliseconds
//! shot name            write name.png into the same folder
//! close                ask the window to close
//! ```
//! `done.txt` appears when the script is through.

use eframe::egui::{self, Event, Modifiers, PointerButton, pos2, vec2};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Drive {
    queue: VecDeque<String>,
    wait: Option<Instant>,
    running: bool,
    quiet: u32,
}

fn dir() -> Option<PathBuf> {
    std::env::var_os("PACKBUN_DRIVE").map(PathBuf::from)
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Second monitor, no focus.
pub fn window(v: egui::ViewportBuilder) -> egui::ViewportBuilder {
    let pos = std::env::var("PACKBUN_POS").unwrap_or_default();
    let mut it = pos.split(',').filter_map(|s| s.trim().parse::<f32>().ok());
    let v = v.with_active(false);
    match (it.next(), it.next()) {
        (Some(x), Some(y)) => v.with_position([x, y]),
        _ => v,
    }
}

impl Drive {
    pub fn feed(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, busy: bool) {
        let Some(dir) = dir() else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        // The person at the PC may have the pointer over the window.
        raw.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_)
                    | Event::PointerGone
                    | Event::PointerButton { .. }
                    | Event::MouseMoved(_)
                    | Event::MouseWheel { .. }
            )
        });
        if self.queue.is_empty() && !self.running {
            let f = dir.join("cmd.txt");
            if let Ok(t) = std::fs::read_to_string(&f) {
                let _ = std::fs::remove_file(&f);
                self.queue = t
                    .lines()
                    .map(|l| l.trim_end().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                self.running = true;
            }
        }
        if !self.running {
            return;
        }
        if self.wait.is_some_and(|w| Instant::now() < w) {
            return;
        }
        self.wait = None;
        let Some(line) = self.queue.pop_front() else {
            self.running = false;
            let _ = std::fs::write(dir.join("done.txt"), "ok");
            return;
        };
        let (cmd, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let nums: Vec<f32> = rest
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        let at = |i: usize| nums.get(i).copied().unwrap_or(0.0);
        let mut pause = 120;
        match cmd {
            "move" => raw.events.push(Event::PointerMoved(pos2(at(0), at(1)))),
            "click" => {
                let pos = pos2(at(0), at(1));
                raw.events.push(Event::PointerMoved(pos));
                raw.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                });
                self.queue
                    .push_front(format!("release {} {}", pos.x, pos.y));
                pause = 40;
            }
            "release" => raw.events.push(Event::PointerButton {
                pos: pos2(at(0), at(1)),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }),
            "scroll" => {
                raw.events.push(Event::PointerMoved(pos2(at(0), at(1))));
                raw.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, at(2)),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                });
                pause = 500;
            }
            "type" => raw.events.push(Event::Text(rest.to_string())),
            "key" => {
                let (m, k) = match rest.strip_prefix("Ctrl+") {
                    Some(k) => (Modifiers::COMMAND, k),
                    None => (Modifiers::NONE, rest),
                };
                if let Some(key) = egui::Key::from_name(k) {
                    raw.events.push(Event::ModifiersChanged(m));
                    for pressed in [true, false] {
                        raw.events.push(Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: m,
                        });
                    }
                    raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
                }
            }
            "drop" => raw
                .dropped_files
                .push(std::sync::Arc::new(Dropped(PathBuf::from(rest)))),
            "size" => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(at(0), at(1))));
                pause = 400;
            }
            "idle" => {
                self.quiet = if busy { 0 } else { self.quiet + 1 };
                if self.quiet < 5 {
                    self.queue.push_front(line.clone());
                } else {
                    self.quiet = 0;
                }
            }
            "wait" => pause = at(0) as u64,
            "shot" => {
                let f = dir.join(format!("{rest}.png"));
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |img| {
                        let [w, h] = img.size;
                        let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                        let _ = image::save_buffer(
                            f,
                            &bytes,
                            w as u32,
                            h as u32,
                            image::ColorType::Rgba8,
                        );
                    }),
                ));
                pause = 400;
            }
            "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => eprintln!("drive: unknown command {line}"),
        }
        self.wait = Some(Instant::now() + Duration::from_millis(pause));
    }
}
