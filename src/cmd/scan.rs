use crate::analyze::{Ctx, Jars, Want, analyze};
use crate::meta::Detected;
use crate::model::{Entry, Format, Kind, Pack};
use crate::report::{self, bold, dim};
use anyhow::{Result, bail};
use rayon::prelude::*;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub file: String,
    pub kind: Kind,
    pub name: String,
    pub version: String,
    pub mod_ids: Vec<String>,
    pub loaders: Vec<String>,
    pub modrinth: Option<String>,
    pub curseforge: Option<String>,
    pub sha1: String,
    /// For the window; not part of `--json`.
    #[serde(skip)]
    pub icon: Option<String>,
}

impl Row {
    /// "Fabric mod", "resource pack"...
    pub fn what(&self) -> String {
        if self.kind == Kind::Mod && !self.loaders.is_empty() {
            format!("{} mod", self.loaders.join("/"))
        } else {
            self.kind.label().to_string()
        }
    }
}

fn collect(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_file() {
            out.push(p.clone());
        } else if p.is_dir() {
            let root = crate::pack::folder::game_root(p);
            let subs: Vec<PathBuf> = ["mods", "resourcepacks", "shaderpacks"]
                .iter()
                .map(|s| root.join(s))
                .filter(|d| d.is_dir())
                .collect();
            let dirs = if subs.is_empty() {
                vec![p.clone()]
            } else {
                subs
            };
            for d in dirs {
                for e in std::fs::read_dir(&d)?.flatten() {
                    let f = e.path();
                    let n = f.to_string_lossy().to_ascii_lowercase();
                    if f.is_file()
                        && (n.ends_with(".jar") || n.ends_with(".zip") || n.ends_with(".disabled"))
                    {
                        out.push(f);
                    }
                }
            }
        } else {
            bail!("{} doesn't exist", p.display());
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Looks up each jar or zip (folders: the ones inside).
pub fn identify(ctx: &Ctx, paths: &[PathBuf]) -> Result<Vec<Row>> {
    let files = collect(paths)?;
    if files.is_empty() {
        bail!("no .jar or .zip files found in the given paths");
    }
    let entries: Vec<Result<Entry>> = files
        .par_iter()
        .map(|f| {
            let bytes =
                std::fs::read(f).map_err(|e| anyhow::anyhow!("can't read {}: {e}", f.display()))?;
            let name = f
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut e = Entry::new(format!("mods/{name}"));
            e.set_bytes_hashes(&bytes);
            let d = crate::meta::inspect_cached(e.hashes.sha1.as_deref().unwrap_or(""), &bytes);
            e.kind = match d {
                Detected::Unknown => Kind::Other,
                ref d => d.kind(),
            };
            e.local = Some(f.clone());
            Ok(e)
        })
        .collect();
    let mut pack = Pack::new(Format::Folder);
    for e in entries {
        pack.entries.push(e?);
    }
    // analyze only reads metadata for Kind::Mod; we did it above for everything.
    let a = analyze(
        ctx,
        &mut pack,
        &Want {
            jars: Jars::Local,
            modrinth: true,
            curseforge: true,
        },
    );
    let rows: Vec<Row> = (0..pack.entries.len())
        .map(|i| {
            let e = &pack.entries[i];
            let d = e.hashes.sha1.as_deref().and_then(crate::meta::cached);
            let (ids, loaders, meta_name, meta_ver) = match &d {
                Some(Detected::Mod(m)) => (
                    m.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
                    m.iter().map(|m| m.loader.to_string()).collect::<Vec<_>>(),
                    m.first().map(|m| m.name.clone()).unwrap_or_default(),
                    m.first().map(|m| m.version.clone()).unwrap_or_default(),
                ),
                _ => (vec![], vec![], String::new(), String::new()),
            };
            let info = &a.infos[i];
            let mut name = a.name(&pack, i);
            if info.mrp.is_none() && info.cfm.is_none() && !meta_name.is_empty() {
                name = meta_name;
            }
            let mut version = a.version(&pack, i);
            if version.is_empty() {
                version = meta_ver;
            }
            Row {
                file: e.file_name().to_string(),
                kind: e.kind,
                name,
                version,
                mod_ids: ids,
                loaders,
                icon: a.icon(i),
                modrinth: info.mrp.as_ref().map(|p| p.page()),
                curseforge: info.cfm.as_ref().map(|m| m.links.website_url.clone()),
                sha1: e.hashes.sha1.clone().unwrap_or_default(),
            }
        })
        .collect();
    Ok(rows)
}

pub fn run(ctx: &Ctx, paths: &[PathBuf], json: bool) -> Result<i32> {
    let rows = identify(ctx, paths)?;
    let notes = ctx.take_notes();
    if json {
        report::json_out(&serde_json::json!({ "files": rows, "notes": notes }))?;
        return Ok(0);
    }
    report::header(&format!(
        "{} scan: {} file(s)",
        crate::brand::NAME,
        rows.len()
    ));
    println!();
    let mut unknown = 0;
    for r in &rows {
        println!("{}  {}", bold(&r.file), dim(&r.what()));
        let mut found = false;
        if let Some(m) = &r.modrinth {
            println!("    Modrinth:   {} {}  {}", r.name, r.version, dim(m));
            found = true;
        }
        if let Some(c) = &r.curseforge {
            println!("    CurseForge: {}", dim(c));
            found = true;
        }
        if !found {
            unknown += 1;
            if r.mod_ids.is_empty() {
                println!("    not found online");
            } else {
                println!(
                    "    not found online; jar says {} {} (id {})",
                    r.name,
                    r.version,
                    r.mod_ids.join(", ")
                );
            }
        }
    }
    println!();
    println!("{} identified, {} not found", rows.len() - unknown, unknown);
    if !paths.is_empty() && paths.iter().any(|p| p.is_dir()) {
        println!(
            "{}",
            dim(&format!(
                "To turn a folder into a pack: {} convert <folder> --to modrinth",
                crate::brand::BIN
            ))
        );
    }
    report::print_notes(&notes);
    Ok(0)
}
