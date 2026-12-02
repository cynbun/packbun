//! System file dialogs and "show in folder". Dialogs run beside the window,
//! so it keeps drawing while one is open.

use crate::app::App;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

pub enum Ask {
    Pack,
    Folder,
    Log,
    Jars,
    /// A new file: suggested name, what it is, extension.
    Save(String, &'static str, &'static str),
}

struct Unpark(std::thread::Thread);
impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

type Picked = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

fn block_on(mut f: Picked) -> Vec<PathBuf> {
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::park(),
        }
    }
}

fn one(h: Option<rfd::FileHandle>) -> Vec<PathBuf> {
    h.map(|h| h.path().to_path_buf()).into_iter().collect()
}

impl App {
    /// Opens a file dialog; `done` runs with what was picked (never empty).
    pub fn ask(
        &mut self,
        ask: Ask,
        start: Option<&Path>,
        done: impl FnOnce(&mut App, Vec<PathBuf>) + Send + 'static,
    ) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let mut d = rfd::AsyncFileDialog::new();
        if let Some(w) = &self.window {
            d = d.set_parent(&**w);
        }
        let dir = start
            .map(Path::to_path_buf)
            .or_else(|| self.store.last_dir.clone())
            .filter(|p| p.is_dir());
        if let Some(p) = dir {
            d = d.set_directory(p);
        }
        // Created here because some systems want dialogs from the main thread.
        let fut: Picked = match ask {
            Ask::Pack => {
                let f = d
                    .set_title("Open a modpack")
                    .add_filter("Modpacks (.mrpack, .zip)", &["mrpack", "zip"])
                    .pick_file();
                Box::pin(async move { one(f.await) })
            }
            Ask::Folder => {
                let f = d.set_title("Choose a folder").pick_folder();
                Box::pin(async move { one(f.await) })
            }
            Ask::Log => {
                let f = d
                    .set_title("Open a crash report or log")
                    .add_filter("Logs and crash reports", &["txt", "log"])
                    .add_filter("All files", &["*"])
                    .pick_file();
                Box::pin(async move { one(f.await) })
            }
            Ask::Jars => {
                let f = d
                    .set_title("Choose jars or zips")
                    .add_filter("Jars and zips", &["jar", "zip", "disabled"])
                    .pick_files();
                Box::pin(async move {
                    f.await
                        .unwrap_or_default()
                        .iter()
                        .map(|h| h.path().to_path_buf())
                        .collect()
                })
            }
            Ask::Save(name, what, ext) => {
                let mut d = d.set_title("Save as").set_file_name(name);
                if !ext.is_empty() {
                    d = d.add_filter(what, &[ext]);
                }
                let f = d.save_file();
                Box::pin(async move { one(f.await) })
            }
        };
        let send = self.sender();
        std::thread::spawn(move || {
            let picked = block_on(fut);
            send.apply(move |app| {
                app.dialog_open = false;
                let Some(first) = picked.first() else { return };
                let dir = if first.is_dir() {
                    Some(first.as_path())
                } else {
                    first.parent()
                };
                app.store.last_dir = dir.map(Path::to_path_buf);
                done(app, picked);
            });
        });
    }
}

/// Opens the file manager at a file or folder.
pub fn show_in_folder(p: &Path) {
    #[cfg(windows)]
    if p.is_file() {
        use std::os::windows::process::CommandExt;
        // explorer wants its own quoting: /select,"path"
        let arg = format!("/select,\"{}\"", p.display());
        if std::process::Command::new("explorer.exe")
            .raw_arg(arg)
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    let dir = if p.is_dir() {
        p
    } else {
        p.parent().unwrap_or(p)
    };
    let _ = open::that_detached(dir);
}

pub fn is_web_link(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Opens a project page. Only web links, since they can come from pack files.
pub fn open_link(url: &str) {
    if is_web_link(url) {
        let _ = open::that_detached(url);
    }
}

/// First name that isn't taken: `pack-edited.mrpack`, `pack-edited-2.mrpack`...
pub fn unused(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    let is_dir = p.is_dir();
    let stem = if is_dir { p.file_name() } else { p.file_stem() }
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = if is_dir { None } else { p.extension() }
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..1000)
        .map(|n| p.with_file_name(format!("{stem}-{n}{ext}")))
        .find(|q| !q.exists())
        .unwrap_or(p)
}

/// The path with its existing part spelled the way the disk has it.
pub fn real(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    for a in p.ancestors() {
        if let Ok(c) = a.canonicalize() {
            return rest.iter().rev().fold(c, |c, r| c.join(r));
        }
        if let Some(n) = a.file_name() {
            rest.push(n.to_os_string());
        }
    }
    p.to_path_buf()
}

/// Same path as far as the text goes, without asking the disk.
pub fn same_text(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let p: PathBuf = p.components().collect();
        let s = p.to_string_lossy().into_owned();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

/// Size and time of a file, to notice that something else changed it.
pub type Stamp = Option<(u64, std::time::SystemTime)>;

pub fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok().filter(|m| m.is_file())?;
    Some((m.len(), m.modified().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_names_count_up() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("My Pack 1.0.mrpack");
        assert_eq!(unused(p.clone()), p);
        std::fs::write(&p, b"x").unwrap();
        let two = d.path().join("My Pack 1.0-2.mrpack");
        assert_eq!(unused(p.clone()), two);
        std::fs::write(&two, b"x").unwrap();
        assert_eq!(unused(p), d.path().join("My Pack 1.0-3.mrpack"));
        let dir = d.path().join("Inst 1.0");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(unused(dir), d.path().join("Inst 1.0-2"));
    }

    #[test]
    fn only_web_links_open() {
        assert!(is_web_link("https://modrinth.com/mod/sodium"));
        assert!(!is_web_link("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_web_link("calc.exe"));
    }
}
