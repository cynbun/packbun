use crate::Global;
use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::model::{CurseForgeRef, Entry, Kind, Loader, ModrinthRef, Pack};
use crate::modrinth::Version;
use crate::report::{self, bold, dim};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Update {
    #[serde(skip)]
    pub index: usize,
    pub name: String,
    pub from: String,
    pub to: String,
    pub channel: String,
    pub source: &'static str,
    #[serde(skip)]
    pub entry: Entry,
}

fn lookups() -> Want {
    Want {
        jars: Jars::Local,
        modrinth: true,
        curseforge: true,
    }
}

fn entry_from_mr(old: &Entry, v: &Version) -> Option<Entry> {
    let f = v.primary_file()?;
    let dir = old.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("mods");
    let mut e = Entry::new(format!(
        "{dir}/{}",
        crate::pack::safe_file_name(&f.filename)
    ));
    e.kind = old.kind;
    e.name = old.name.clone();
    e.hashes.sha1 = Some(f.hashes.sha1.to_ascii_lowercase());
    e.hashes.sha512 = Some(f.hashes.sha512.to_ascii_lowercase());
    e.size = Some(f.size);
    e.source.urls = vec![f.url.clone()];
    e.source.modrinth = Some(ModrinthRef {
        project_id: v.project_id.clone(),
        version_id: v.id.clone(),
    });
    e.env = old.env;
    e.optional = old.optional;
    e.page = old.page.clone();
    Some(e)
}

fn entry_from_cf(old: &Entry, f: &crate::curseforge::File) -> Entry {
    let dir = old.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("mods");
    let mut e = Entry::new(format!(
        "{dir}/{}",
        crate::pack::safe_file_name(&f.file_name)
    ));
    e.kind = old.kind;
    e.name = old.name.clone();
    e.hashes.sha1 = f.sha1();
    e.hashes.murmur2 = Some(f.file_fingerprint as u32);
    e.size = Some(f.file_length);
    if let Some(u) = &f.download_url {
        e.source.urls = vec![u.clone()];
    }
    e.source.curseforge = Some(CurseForgeRef {
        project_id: f.mod_id,
        file_id: f.id,
    });
    e.env = old.env;
    e.optional = old.optional;
    e.page = old.page.clone();
    e
}

fn is_release(t: &str) -> bool {
    t == "release" || t.is_empty()
}

/// release 0, beta 1, alpha 2. Updates never go to a less stable channel unless asked.
fn rank(t: &str) -> u8 {
    match t {
        "beta" => 1,
        "alpha" => 2,
        _ => 0,
    }
}

pub fn compute(ctx: &Ctx, pack: &Pack, a: &Analysis, allow_beta: bool) -> Vec<Update> {
    let mut out = Vec::new();
    let mc: Vec<&str> = if pack.minecraft.is_empty() {
        vec![]
    } else {
        vec![pack.minecraft.as_str()]
    };
    let loaders = super::mr_loaders(pack);
    let mut mod_hashes = Vec::new();
    let mut other_hashes = Vec::new();
    for (i, e) in pack.entries.iter().enumerate() {
        if a.infos[i].mr.is_none() || e.is_disabled() {
            continue;
        }
        let Some(h) = e.hashes.sha1.clone() else {
            continue;
        };
        if e.kind == Kind::Mod {
            mod_hashes.push(h);
        } else {
            other_hashes.push(h);
        }
    }
    let mut latest: HashMap<String, Version> = HashMap::new();
    if !mod_hashes.is_empty() {
        match ctx.mr().latest_by_sha1(&mod_hashes, &loaders, &mc) {
            Ok(m) => latest.extend(m),
            Err(e) => ctx.net_failed("Modrinth update lookup", &e),
        }
    }
    if !other_hashes.is_empty() {
        match ctx.mr().latest_by_sha1(&other_hashes, &[], &mc) {
            Ok(m) => latest.extend(m),
            Err(e) => ctx.net_failed("Modrinth update lookup", &e),
        }
    }
    let cf_pack = pack.format == crate::model::Format::CurseForge;
    for (i, e) in pack.entries.iter().enumerate() {
        // In a CurseForge pack, CurseForge files are updated from CurseForge so
        // they stay manifest links instead of turning into bundled jars.
        if cf_pack && e.source.curseforge.is_some() {
            continue;
        }
        let Some(cur) = &a.infos[i].mr else { continue };
        let Some(h) = &e.hashes.sha1 else { continue };
        let Some(mut new) = latest.get(&h.to_ascii_lowercase()).cloned() else {
            continue;
        };
        if new.id == cur.id {
            continue;
        }
        if !allow_beta && rank(&new.version_type) > rank(&cur.version_type) {
            let kind_loaders: Vec<&str> = if e.kind == Kind::Mod {
                loaders.clone()
            } else {
                vec![]
            };
            let releases = ctx
                .mr()
                .project_versions(&cur.project_id, &kind_loaders, &mc)
                .unwrap_or_default();
            match releases
                .into_iter()
                .filter(|v| rank(&v.version_type) <= rank(&cur.version_type))
                .max_by(|x, y| x.date_published.cmp(&y.date_published))
            {
                Some(r) if r.id != cur.id && r.date_published > cur.date_published => new = r,
                _ => continue,
            }
        }
        if new.date_published <= cur.date_published {
            continue;
        }
        let Some(entry) = entry_from_mr(e, &new) else {
            continue;
        };
        out.push(Update {
            index: i,
            name: a.name(pack, i),
            from: cur.version_number.clone(),
            to: new.version_number.clone(),
            channel: new.version_type.clone(),
            source: "modrinth",
            entry,
        });
    }

    // CurseForge-only files.
    let cf = ctx.cf();
    if cf.available() {
        let loader_type = pack.loader.curseforge_type();
        let mut want_files = Vec::new();
        let mut picks = Vec::new();
        for (i, e) in pack.entries.iter().enumerate() {
            let via_cf = cf_pack && e.source.curseforge.is_some();
            if (a.infos[i].mr.is_some() && !via_cf) || e.is_disabled() {
                continue;
            }
            let (Some(f), Some(m)) = (&a.infos[i].cf, &a.infos[i].cfm) else {
                continue;
            };
            let best = m
                .latest_files_indexes
                .iter()
                .filter(|x| pack.minecraft.is_empty() || x.game_version == pack.minecraft)
                .filter(|x| {
                    e.kind != Kind::Mod
                        || x.mod_loader
                            .is_none_or(|l| l == loader_type || loader_type == 0)
                })
                .filter(|x| allow_beta || x.release_type <= f.release_type.max(1))
                .max_by_key(|x| x.file_id);
            if let Some(b) = best
                && b.file_id > f.id
            {
                want_files.push(b.file_id);
                picks.push((i, b.file_id));
            }
        }
        if !want_files.is_empty() {
            match cf.files(&want_files) {
                Ok(files) => {
                    for (i, fid) in picks {
                        let Some(nf) = files.get(&fid) else { continue };
                        let cur = a.infos[i]
                            .cf
                            .as_ref()
                            .map(|f| f.display_name.clone())
                            .unwrap_or_default();
                        out.push(Update {
                            index: i,
                            name: a.name(pack, i),
                            from: cur,
                            to: nf.display_name.clone(),
                            channel: crate::curseforge::release_label(nf.release_type).to_string(),
                            source: "curseforge",
                            entry: entry_from_cf(&pack.entries[i], nf),
                        });
                    }
                }
                Err(e) => ctx.net_failed("CurseForge update lookup", &e),
            }
        }
    }
    out.sort_by_key(|u| u.name.to_ascii_lowercase());
    out
}

pub fn list(ctx: &Ctx, g: &Global, path: &Path, allow_beta: bool, json: bool) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let a = analyze(ctx, &mut pack, &lookups());
    let ups = compute(ctx, &pack, &a, allow_beta);
    if json {
        report::json_out(&serde_json::json!({ "updates": ups, "notes": ctx.take_notes() }))?;
        return Ok(0);
    }
    super::print_pack_header("updates", &pack);
    println!();
    print_updates(&ups);
    if !ups.is_empty() {
        println!();
        println!(
            "{}",
            dim(&format!(
                "Apply with: {} update {} [names...]",
                crate::brand::BIN,
                super::check::shell_quote(&path.display().to_string())
            ))
        );
    }
    report::print_notes(&ctx.take_notes());
    Ok(0)
}

fn print_updates(ups: &[Update]) {
    if ups.is_empty() {
        println!("Everything is up to date.");
        return;
    }
    let w = ups
        .iter()
        .map(|u| u.name.chars().count())
        .max()
        .unwrap_or(10)
        .min(36);
    for u in ups {
        let chan = if is_release(&u.channel) {
            String::new()
        } else {
            format!(" [{}]", u.channel)
        };
        println!(
            "  {:<w$}  {} -> {}{chan}",
            bold(&report::clip(&u.name, w)),
            dim(&report::clip(&u.from, 30)),
            report::clip(&u.to, 30),
            w = w
        );
    }
    println!();
    println!("{}", report::plural(ups.len(), "update"));
}

fn matches_name(pack: &Pack, a: &Analysis, i: usize, q: &str) -> bool {
    let q = crate::rules::norm(q);
    let e = &pack.entries[i];
    crate::rules::norm(&a.name(pack, i)) == q
        || crate::rules::norm(e.file_name()) == q
        || a.ids(pack, i).iter().any(|id| crate::rules::norm(id) == q)
}

pub fn apply(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    only: &[String],
    output: Option<&Path>,
    allow_beta: bool,
    dry_run: bool,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let a = analyze(ctx, &mut pack, &lookups());
    let mut ups = compute(ctx, &pack, &a, allow_beta);
    if !only.is_empty() {
        for q in only {
            if !ups.iter().any(|u| matches_name(&pack, &a, u.index, q)) {
                let exists = (0..pack.entries.len()).any(|i| matches_name(&pack, &a, i, q));
                if exists {
                    println!("{q}: no update available");
                } else {
                    println!("{q}: not in the pack");
                }
            }
        }
        ups.retain(|u| only.iter().any(|q| matches_name(&pack, &a, u.index, q)));
    }
    super::print_pack_header(
        if dry_run {
            "update (dry run)"
        } else {
            "update"
        },
        &pack,
    );
    println!();
    print_updates(&ups);
    report::print_notes(&ctx.take_notes());
    if ups.is_empty() || dry_run {
        return Ok(0);
    }
    apply_updates(ctx, &mut pack, &ups)?;
    let out = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| crate::pack::sibling_path(path, "updated", pack.format));
    println!();
    super::save(ctx, &pack, &out)?;
    Ok(0)
}

/// Swaps the updated files into the pack (in memory).
pub fn apply_updates(ctx: &Ctx, pack: &mut Pack, ups: &[Update]) -> Result<()> {
    for u in ups {
        if u.entry.source.urls.is_empty() && pack.format != crate::model::Format::CurseForge {
            bail!(
                "{} {} can't be downloaded from CurseForge (the author turned off third-party downloads). Update it by hand.",
                u.name,
                u.to
            );
        }
        let mut e = u.entry.clone();
        // CurseForge gives no sha512, which a .mrpack needs; hash the file ourselves.
        if pack.format == crate::model::Format::Modrinth && e.hashes.sha512.is_none() {
            let bytes = ctx.fetch(&e)?;
            e.set_bytes_hashes(&bytes);
        }
        pack.entries[u.index] = e;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Readiness {
    #[serde(skip)]
    pub index: usize,
    pub name: String,
    /// None: not found on Modrinth or CurseForge.
    pub ready: Option<bool>,
    pub version: Option<String>,
    pub library: bool,
}

/// Which mods have a version for another Minecraft version or loader.
pub fn readiness(
    ctx: &Ctx,
    pack: &Pack,
    a: &Analysis,
    to: &str,
    target_loader: Loader,
) -> Vec<Readiness> {
    let loaders: Vec<&str> = target_loader
        .accepts()
        .iter()
        .map(|l| l.modrinth())
        .collect();
    let hashes: Vec<String> = (0..pack.entries.len())
        .filter(|&i| pack.entries[i].kind == Kind::Mod && a.infos[i].mr.is_some())
        .filter_map(|i| pack.entries[i].hashes.sha1.clone())
        .collect();
    let latest = match ctx.mr().latest_by_sha1(&hashes, &loaders, &[to]) {
        Ok(m) => m,
        Err(e) => {
            ctx.net_failed("Modrinth lookup", &e);
            HashMap::new()
        }
    };
    let mut rows = Vec::new();
    for (i, e) in pack.entries.iter().enumerate() {
        if e.kind != Kind::Mod || e.is_disabled() {
            continue;
        }
        let info = &a.infos[i];
        let library = info.mrp.as_ref().is_some_and(|p| p.is_library());
        let (ready, version) = if info.mr.is_some() {
            match e
                .hashes
                .sha1
                .as_ref()
                .and_then(|h| latest.get(&h.to_ascii_lowercase()))
            {
                Some(v) => (Some(true), Some(v.version_number.clone())),
                None => (Some(false), None),
            }
        } else if let Some(m) = &info.cfm {
            let lt = target_loader.curseforge_type();
            let hit = m
                .latest_files_indexes
                .iter()
                .find(|x| x.game_version == to && x.mod_loader.is_none_or(|l| l == lt));
            (Some(hit.is_some()), hit.map(|h| h.filename.clone()))
        } else {
            (None, None)
        };
        rows.push(Readiness {
            index: i,
            name: a.name(pack, i),
            ready,
            version,
            library,
        });
    }
    rows.sort_by_key(|r| r.name.to_ascii_lowercase());
    rows
}

pub fn upgrade_check(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    to: &str,
    to_loader: Option<&str>,
    json: bool,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let target_loader = match to_loader {
        Some(l) => Loader::parse(l).ok_or_else(|| anyhow::anyhow!("unknown loader '{l}'"))?,
        None => pack.loader,
    };
    if ctx.net.offline {
        bail!("upgrade-check needs the network (it asks Modrinth what exists for {to}).");
    }
    let a = analyze(ctx, &mut pack, &lookups());
    let rows = readiness(ctx, &pack, &a, to, target_loader);
    let ready = rows.iter().filter(|r| r.ready == Some(true)).count();
    let not_ready = rows.iter().filter(|r| r.ready == Some(false)).count();
    let unknown = rows.iter().filter(|r| r.ready.is_none()).count();
    if json {
        report::json_out(&serde_json::json!({
            "to": to, "loader": target_loader, "ready": ready, "not_ready": not_ready,
            "unknown": unknown, "mods": rows, "notes": ctx.take_notes(),
        }))?;
        return Ok(0);
    }
    super::print_pack_header("upgrade-check", &pack);
    println!("Target: {target_loader} on {to}");
    println!();
    let total = rows.len().max(1);
    println!(
        "{} of {} mods have a {target_loader} {to} version ({}%)",
        ready,
        rows.len(),
        ready * 100 / total
    );
    if not_ready > 0 {
        report::section("Not available yet");
        for r in rows.iter().filter(|r| r.ready == Some(false)) {
            let lib = if r.library {
                dim(" (library)")
            } else {
                String::new()
            };
            println!("  {}{lib}", r.name);
        }
    }
    if unknown > 0 {
        report::section(if ctx.cf().available() {
            "Unknown (not found on Modrinth or CurseForge)"
        } else {
            "Unknown (not on Modrinth; CurseForge not checked without a key)"
        });
        for r in rows.iter().filter(|r| r.ready.is_none()) {
            println!("  {}", r.name);
        }
    }
    report::print_notes(&ctx.take_notes());
    Ok(0)
}
