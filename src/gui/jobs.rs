//! Background work. Every task gets its own thread, network context and
//! monitor; the result comes back as a closure the window runs.

use crate::app::App;
use eframe::egui;
use packbun_core::analyze::Ctx;
use packbun_core::net::Net;
use packbun_core::report::Monitor;
use std::sync::Arc;
use std::sync::mpsc::Sender;

pub type Apply = Box<dyn FnOnce(&mut App) + Send>;

/// What a task is for. One task per slot: a new one replaces the old.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Open,
    Names,
    Check,
    Updates,
    Suggest,
    Upgrade,
    Search,
    /// Working out a change before the review dialog.
    Prepare,
    Compare,
    Crash,
    Scan,
    Versions,
    Instances,
    Cache,
    /// Anything that writes files. These are never replaced or dropped.
    Write,
}

impl Slot {
    /// Tied to the pack that's open: stopped when another one is opened.
    fn of_pack(self) -> bool {
        matches!(
            self,
            Slot::Names
                | Slot::Check
                | Slot::Updates
                | Slot::Suggest
                | Slot::Upgrade
                | Slot::Prepare
        )
    }
}

pub struct Job {
    pub id: u64,
    pub slot: Slot,
    pub title: String,
    pub monitor: Arc<Monitor>,
}

/// Hands results to the window from another thread.
#[derive(Clone)]
pub struct Mailbox {
    pub tx: Sender<Apply>,
    pub ctx: egui::Context,
}

impl Mailbox {
    pub fn apply(&self, f: impl FnOnce(&mut App) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
        self.ctx.request_repaint();
    }
}

/// The error a stopped write task ends with.
pub const STOPPED: &str = "stopped";

/// A finished task: what it found and notes about what was skipped.
pub type Outcome<T> = Result<(T, Vec<String>), String>;

impl App {
    pub fn sender(&self) -> Mailbox {
        self.mail.clone()
    }

    pub fn busy(&self, slot: Slot) -> bool {
        self.jobs.iter().any(|j| j.slot == slot)
    }

    /// Stops a task without a word, because its result isn't wanted any more.
    pub fn drop_job(&mut self, slot: Slot) {
        self.jobs.retain(|j| {
            if j.slot == slot {
                j.monitor.cancel();
            }
            j.slot != slot
        });
    }

    /// A write task that ended badly. Being stopped isn't worth a dialog.
    pub fn write_failed(&mut self, title: &str, e: String) {
        if e != STOPPED {
            self.fail(title, e);
        }
    }

    /// Stops everything that belongs to the pack being closed.
    pub fn stop_pack_jobs(&mut self) {
        self.jobs.retain(|j| {
            if j.slot.of_pack() {
                j.monitor.cancel();
            }
            !j.slot.of_pack()
        });
    }

    /// Runs `work` on a thread and `done` with its result in the window.
    /// `done` isn't called when the task was stopped or replaced.
    pub fn spawn<T: Send + 'static>(
        &mut self,
        slot: Slot,
        title: impl Into<String>,
        work: impl FnOnce(&Ctx) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut App, Outcome<T>) + Send + 'static,
    ) {
        if slot == Slot::Write && self.busy(Slot::Write) {
            self.toast_bad("Something is still being written. Wait for it or stop it first.");
            return;
        }
        self.jobs.retain(|j| {
            if j.slot == slot {
                j.monitor.cancel();
            }
            j.slot != slot
        });
        self.next_job += 1;
        let id = self.next_job;
        let monitor = Arc::new(Monitor::quiet());
        self.jobs.push(Job {
            id,
            slot,
            title: title.into(),
            monitor: monitor.clone(),
        });
        let mail = self.sender();
        let offline = self.store.offline;
        std::thread::spawn(move || {
            let ctx = Ctx::new(Net::with_monitor(offline, false, true, monitor.clone()));
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&ctx)));
            let outcome = match r {
                Ok(Ok(v)) => Ok((v, ctx.take_notes())),
                Ok(Err(e)) => Err(format!("{e:#}")),
                Err(_) if slot == Slot::Write => {
                    Err("This hit a bug and stopped. If it was filling a folder, that folder may be incomplete.".into())
                }
                Err(_) => Err("This hit a bug and stopped. Nothing was written.".into()),
            };
            mail.apply(move |app| {
                let Some(n) = app.jobs.iter().position(|j| j.id == id) else {
                    return; // replaced by a newer one, or its pack was closed
                };
                let job = app.jobs.remove(n);
                // Writing that finished before the stop arrived still counts.
                let written = job.slot == Slot::Write && outcome.is_ok();
                if monitor.is_cancelled() && !written {
                    let more = if job.slot == Slot::Write {
                        ". Files already written stay where they are."
                    } else {
                        ""
                    };
                    app.toast(format!("Stopped: {}{more}", job.title));
                    if job.slot == Slot::Write {
                        done(app, Err(STOPPED.into()));
                    }
                    return;
                }
                done(app, outcome);
            });
        });
    }
}
