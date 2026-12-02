//! Findings and terminal output.

use serde::{Deserialize, Serialize};
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warn,
    Info,
    Tip,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn ",
            Severity::Info => "info ",
            Severity::Tip => "tip  ",
        }
    }
    fn color(self) -> &'static str {
        match self {
            Severity::Error => "31;1",
            Severity::Warn => "33;1",
            Severity::Info => "36",
            Severity::Tip => "32",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub severity: Severity,
    /// Short machine-friendly category, e.g. `missing-dependency`.
    pub code: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Files or mods this is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
    /// What would fix it, for the window's buttons. Not part of `--json`.
    #[serde(skip)]
    pub fix: Option<Fix>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fix {
    /// Add this project (a Modrinth slug, id or mod id, or `cf:<id>`).
    Add(String),
    /// See what updates there are.
    Updates,
    /// The cleanup in `optimize` takes care of it.
    Optimize,
    /// Performance mods in `recommend`.
    Recommend,
    /// The pack's loader or Minecraft version has to change.
    Platform,
    /// `check` says more.
    Check,
}

impl Finding {
    pub fn new(severity: Severity, code: &str, title: impl Into<String>) -> Finding {
        Finding {
            severity,
            code: code.to_string(),
            title: title.into(),
            detail: None,
            hint: None,
            subjects: vec![],
            fix: None,
        }
    }
    pub fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }
    pub fn fix(mut self, f: Fix) -> Self {
        self.fix = Some(f);
        self
    }
    pub fn subject(mut self, s: impl Into<String>) -> Self {
        self.subjects.push(s.into());
        self
    }
}

pub fn color_on() -> bool {
    static C: OnceLock<bool> = OnceLock::new();
    *C.get_or_init(|| {
        if std::env::var_os("NO_COLOR").is_some() || !std::io::stdout().is_terminal() {
            return false;
        }
        if cfg!(windows) {
            // Old conhost shows escape codes as junk. Windows Terminal, VS Code
            // and most other modern terminals set one of these.
            return std::env::var_os("WT_SESSION").is_some()
                || std::env::var_os("TERM_PROGRAM").is_some()
                || std::env::var_os("TERM").is_some()
                || std::env::var_os("ConEmuANSI").is_some();
        }
        true
    })
}

pub fn paint(code: &str, s: &str) -> String {
    if color_on() {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn bold(s: &str) -> String {
    paint("1", s)
}

pub fn dim(s: &str) -> String {
    paint("2", s)
}

pub fn header(title: &str) {
    println!("{}", bold(title));
}

pub fn section(title: &str) {
    println!();
    println!("{}", bold(title));
}

pub fn print_findings(findings: &[Finding]) {
    let mut sorted: Vec<&Finding> = findings.iter().collect();
    sorted.sort_by_key(|f| f.severity);
    for f in sorted {
        let label = paint(f.severity.color(), &format!("[{}]", f.severity.label()));
        println!("{label} {}", f.title);
        if let Some(d) = &f.detail {
            for line in d.lines() {
                println!("        {line}");
            }
        }
        if let Some(h) = &f.hint {
            println!("        {} {h}", dim("fix:"));
        }
    }
}

pub fn summary_line(findings: &[Finding]) -> String {
    let count = |s| findings.iter().filter(|f| f.severity == s).count();
    let (e, w, i, t) = (
        count(Severity::Error),
        count(Severity::Warn),
        count(Severity::Info),
        count(Severity::Tip),
    );
    let mut parts = vec![plural(e, "error"), plural(w, "warning")];
    if i > 0 {
        parts.push(format!("{i} note{}", if i == 1 { "" } else { "s" }));
    }
    if t > 0 {
        parts.push(plural(t, "tip"));
    }
    parts.join(", ")
}

pub fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// Notes about what was skipped (no key, offline...). Printed once at the end.
pub fn print_notes(notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    println!();
    for n in notes {
        println!("{} {n}", dim("note:"));
    }
}

pub fn json_out<T: Serialize>(v: &T) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

/// `12.3 MB`
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// `1.2M`, `34k`
pub fn count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{}k", n / 1000)
    } else {
        n.to_string()
    }
}

/// `3 days ago`, from a number of seconds.
pub fn ago(secs: u64) -> String {
    match secs {
        0..=119 => "just now".into(),
        120..=7199 => format!("{} minutes ago", secs / 60),
        7200..=172_799 => format!("{} hours ago", secs / 3600),
        172_800..=5_183_999 => format!("{} days ago", secs / 86_400),
        _ => format!("{} months ago", secs / 2_592_000),
    }
}

/// Cuts a string to `max` chars, adding "..." when it was longer.
pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim().replace(['\n', '\r'], " ");
    if s.chars().count() <= max {
        s
    } else {
        let cut: String = s.chars().take(max.saturating_sub(3)).collect();
        format!("{}...", cut.trim_end())
    }
}

/// What a running task is doing right now, for whoever is watching. The
/// command line prints it to stderr; the window reads it and shows a bar.
/// Also carries the "stop" request.
#[derive(Default)]
pub struct Monitor {
    cancelled: AtomicBool,
    /// False: nothing is printed, the window polls `step()` instead.
    terminal: bool,
    step: Mutex<Step>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub label: String,
    pub done: usize,
    /// 0 when there's no count to show.
    pub total: usize,
}

impl Monitor {
    pub fn terminal() -> Monitor {
        Monitor {
            terminal: true,
            ..Default::default()
        }
    }
    pub fn quiet() -> Monitor {
        Monitor::default()
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    pub fn step(&self) -> Step {
        self.step.lock().map(|s| s.clone()).unwrap_or_default()
    }
    /// A line about what's happening ("fetching 12 jar(s)...").
    pub fn status(&self, text: &str) {
        if self.terminal {
            eprintln!("{text}");
        } else {
            self.begin(text, 0);
        }
    }
    /// Like `status`, but only for the window.
    pub fn hint(&self, text: &str) {
        if !self.terminal {
            self.begin(text, 0);
        }
    }
    fn begin(&self, label: &str, total: usize) {
        if let Ok(mut s) = self.step.lock() {
            *s = Step {
                label: label.to_string(),
                done: 0,
                total,
            };
        }
    }
    /// A counted step only the window shows.
    pub fn count(&self, label: &str, total: usize) -> Progress<'_> {
        let mut p = self.progress(label, total);
        p.on = false;
        p
    }
    /// Starts a counted step.
    pub fn progress(&self, label: &str, total: usize) -> Progress<'_> {
        self.begin(label, total);
        Progress {
            monitor: self,
            label: label.to_string(),
            total,
            done: Default::default(),
            on: self.terminal && std::io::stderr().is_terminal() && total > 3,
        }
    }
}

/// Simple progress: on stderr when that's a terminal, and in the monitor.
pub struct Progress<'a> {
    monitor: &'a Monitor,
    label: String,
    total: usize,
    done: std::sync::atomic::AtomicUsize,
    on: bool,
}

impl Progress<'_> {
    pub fn tick(&self) {
        let n = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(mut s) = self.monitor.step.lock()
            && s.label == self.label
        {
            s.done = s.done.max(n);
        }
        if self.on {
            eprint!("\r{} {n}/{}   ", self.label, self.total);
        }
    }
    pub fn finish(&self) {
        if self.on {
            eprint!("\r{}\r", " ".repeat(self.label.len() + 20));
        }
    }
}
