//! Reading and writing packs: .mrpack, CurseForge zip, instance folders.

pub mod cfzip;
pub mod folder;
pub mod mrpack;

use crate::model::{Entry, Format, Kind, OverrideFile, OverrideSide, Pack};
use anyhow::{Context, Result, bail};
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};

/// Gets the bytes for an entry that has to be written out in full.
pub type Fetch<'a> = &'a (dyn Fn(&Entry) -> Result<Vec<u8>> + Sync);

/// Reads any supported pack. Detects the format from the contents, not the name.
pub fn read(path: &Path) -> Result<Pack> {
    if !path.exists() {
        bail!(
            "{} doesn't exist. Give the path to a .mrpack, a CurseForge .zip or an instance folder.",
            path.display()
        );
    }
    let mut pack = if path.is_dir() {
        folder::read(path)?
    } else {
        let bytes =
            std::fs::read(path).with_context(|| format!("can't read {}", path.display()))?;
        read_bytes(&bytes).with_context(|| format!("reading {}", path.display()))?
    };
    pack.origin = Some(path.to_path_buf());
    if pack.name.is_empty() {
        pack.name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    Ok(pack)
}

pub fn read_bytes(bytes: &[u8]) -> Result<Pack> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .context("not a zip file (expected a .mrpack or a CurseForge .zip)")?;
    if zip.by_name("modrinth.index.json").is_ok() {
        return mrpack::read(&mut zip);
    }
    if zip.by_name("manifest.json").is_ok() {
        return cfzip::read(&mut zip);
    }
    bail!(
        "this zip has neither modrinth.index.json nor manifest.json, so it isn't a modpack I can read"
    )
}

/// Which format to write, from the output path.
pub fn format_for(out: &Path, fallback: Format) -> Format {
    let ext = out
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mrpack" => Format::Modrinth,
        "zip" => Format::CurseForge,
        "" if out.is_dir() || fallback == Format::Folder => Format::Folder,
        "" => Format::Folder,
        _ => fallback,
    }
}

/// Writes a pack, returning notes worth showing (files moved to overrides, etc).
pub fn write(pack: &Pack, out: &Path, format: Format, fetch: Fetch) -> Result<Vec<String>> {
    match format {
        Format::Modrinth => {
            let (bytes, notes) = mrpack::write(pack, fetch)?;
            crate::net::write_atomic(out, &bytes)?;
            Ok(notes)
        }
        Format::CurseForge => {
            let (bytes, notes) = cfzip::write(pack, fetch)?;
            crate::net::write_atomic(out, &bytes)?;
            Ok(notes)
        }
        Format::Folder => {
            let from_here = pack.origin.as_ref().is_some_and(|o| same_path(o, out));
            if from_here && pack.format != Format::Folder {
                bail!(
                    "{} is an unpacked {} source; changing it in place isn't supported. Write to a file with -o (for example pack.mrpack).",
                    out.display(),
                    pack.format
                );
            }
            if from_here {
                folder::sync_in_place(pack, fetch)
            } else {
                folder::write(pack, out, None, fetch)
            }
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Rejects absolute paths and `..`, normalizes separators.
pub fn safe_path(p: &str) -> Option<String> {
    let p = p.replace('\\', "/");
    if p.is_empty() || p.starts_with('/') || p.contains(':') {
        return None;
    }
    let mut parts = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => return None,
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// A file name from an API, made safe to use as the last part of a path.
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean: String = base
        .chars()
        .map(|c| {
            if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim_start_matches('.').trim().to_string();
    if clean.is_empty() {
        "file".into()
    } else {
        clean
    }
}

/// Is this override path a pack content file we should model as an Entry?
pub fn is_content_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let kind = Kind::from_path(&lower);
    let depth = lower.matches('/').count();
    let ext_ok = [".jar", ".zip", ".jar.disabled", ".zip.disabled"]
        .iter()
        .any(|e| lower.ends_with(e));
    matches!(kind, Kind::Mod | Kind::ResourcePack | Kind::ShaderPack) && depth == 1 && ext_ok
}

/// Splits an override file into an Entry (mod jars etc) or a plain override.
pub fn push_override(pack: &mut Pack, path: String, bytes: Vec<u8>, side: OverrideSide) {
    if is_content_file(&path) {
        let mut e = Entry::new(path);
        e.set_bytes_hashes(&bytes);
        e.bytes = Some(bytes);
        match side {
            OverrideSide::Client => e.env.server = crate::model::SideSupport::Unsupported,
            OverrideSide::Server => e.env.client = crate::model::SideSupport::Unsupported,
            OverrideSide::Both => {}
        }
        pack.entries.push(e);
    } else {
        pack.overrides.push(OverrideFile { path, side, bytes });
    }
}

/// Reads every file under `prefix/` in a zip as overrides.
pub fn read_overrides<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    pack: &mut Pack,
    prefix: &str,
    side: OverrideSide,
) -> Result<()> {
    let prefix = format!("{}/", prefix.trim_end_matches('/'));
    let names: Vec<String> = crate::meta::zip_names(zip)
        .into_iter()
        .filter(|n| n.starts_with(&prefix) && !n.ends_with('/'))
        .collect();
    for name in names {
        let rel = &name[prefix.len()..];
        let Some(rel) = safe_path(rel) else {
            eprintln!("warning: skipping unsafe path in pack: {name}");
            continue;
        };
        let mut f = zip.by_name(&name)?;
        let mut buf = Vec::with_capacity((f.size() as usize).min(64 << 20));
        f.read_to_end(&mut buf)
            .with_context(|| format!("reading {name} from the pack"))?;
        push_override(pack, rel, buf, side);
    }
    Ok(())
}

pub struct ZipOut {
    w: zip::ZipWriter<Cursor<Vec<u8>>>,
}

impl ZipOut {
    pub fn new() -> Self {
        ZipOut {
            w: zip::ZipWriter::new(Cursor::new(Vec::new())),
        }
    }

    pub fn add(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        // Jars and zips are already compressed.
        let lower = name.to_ascii_lowercase();
        let method =
            if lower.ends_with(".jar") || lower.ends_with(".zip") || lower.ends_with(".png") {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            };
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .large_file(bytes.len() as u64 >= 0xFFFF_FFFF);
        self.w.start_file(name, opts)?;
        self.w.write_all(bytes)?;
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        Ok(self.w.finish()?.into_inner())
    }
}

impl Default for ZipOut {
    fn default() -> Self {
        Self::new()
    }
}

/// Override folder for an entry that has to be carried as a file.
pub fn override_dir_for(e: &Entry) -> &'static str {
    if e.env.client_only() {
        "client-overrides"
    } else if e.env.server_only() {
        "server-overrides"
    } else {
        "overrides"
    }
}

pub fn side_dir(side: OverrideSide) -> &'static str {
    match side {
        OverrideSide::Both => "overrides",
        OverrideSide::Client => "client-overrides",
        OverrideSide::Server => "server-overrides",
    }
}

/// Default output path next to the input: `name-<suffix>.<ext>`.
pub fn sibling_path(input: &Path, suffix: &str, format: Format) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pack".into());
    let name = match format {
        Format::Modrinth => format!("{stem}-{suffix}.mrpack"),
        Format::CurseForge => format!("{stem}-{suffix}.zip"),
        Format::Folder => format!("{stem}-{suffix}"),
    };
    input.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_paths() {
        assert_eq!(safe_path("mods/a.jar").as_deref(), Some("mods/a.jar"));
        assert_eq!(
            safe_path("config\\x.toml").as_deref(),
            Some("config/x.toml")
        );
        assert_eq!(safe_path("./a/./b").as_deref(), Some("a/b"));
        assert!(safe_path("../evil").is_none());
        assert!(safe_path("a/../../evil").is_none());
        assert!(safe_path("/etc/passwd").is_none());
        assert!(safe_path("C:/Windows/x").is_none());
        assert!(safe_path("").is_none());
    }

    #[test]
    fn content_files() {
        assert!(is_content_file("mods/a.jar"));
        assert!(is_content_file("mods/a.jar.disabled"));
        assert!(is_content_file("resourcepacks/x.zip"));
        assert!(!is_content_file("mods/sub/a.jar"));
        assert!(!is_content_file("config/a.jar"));
        assert!(!is_content_file("mods/notes.txt"));
    }
}
