use crate::analyze::{Ctx, Jars, Want, analyze};
use crate::model::{CurseForgeRef, Format, Pack};
use crate::report::{self, dim};
use crate::{Global, Target};
use anyhow::{Result, bail};
use rayon::prelude::*;
use std::path::Path;

pub fn run(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    to: Target,
    output: Option<&Path>,
    keep_cf_urls: bool,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let target = match to {
        Target::Modrinth => Format::Modrinth,
        Target::Curseforge => Format::CurseForge,
    };
    let out = output.map(Path::to_path_buf).unwrap_or_else(|| {
        crate::pack::sibling_path(
            path,
            if target == Format::Modrinth {
                "modrinth"
            } else {
                "curseforge"
            },
            target,
        )
    });
    if crate::pack::format_for(&out, target) != target {
        bail!(
            "the output {} doesn't fit the target format; use a .{} file name",
            out.display(),
            if target == Format::Modrinth {
                "mrpack"
            } else {
                "zip"
            }
        );
    }
    super::print_pack_header(&format!("convert to {target}"), &pack);
    let report = match target {
        Format::CurseForge => to_curseforge(ctx, &mut pack)?,
        Format::Modrinth => to_modrinth(ctx, &mut pack, keep_cf_urls)?,
        Format::Folder => unreachable!(),
    };
    pack.format = target;
    if report.no_key {
        println!(
            "  {} without CURSEFORGE_API_KEY nothing can be matched on CurseForge, so every file goes into overrides.",
            report::paint("33;1", "note:")
        );
        println!(
            "        The pack works, but don't upload it to CurseForge like this. See the README for getting a key."
        );
    }
    println!();
    println!(
        "  {} file(s) linked from {}",
        report.linked,
        if target == Format::Modrinth {
            "Modrinth"
        } else {
            "CurseForge"
        }
    );
    if !report.kept_urls.is_empty() {
        println!(
            "  {} file(s) keep their CurseForge download link {}",
            report.kept_urls.len(),
            dim("(fine for private use; Modrinth rejects packs with these links)")
        );
    }
    if !report.overrides.is_empty() {
        println!();
        println!(
            "{} {} file(s) aren't on {} and are copied into the pack's overrides:",
            report::paint("33;1", "[warn ]"),
            report.overrides.len(),
            if target == Format::Modrinth {
                "Modrinth"
            } else {
                "CurseForge"
            }
        );
        for n in &report.overrides {
            println!("        {n}");
        }
        println!(
            "        {} Redistributing a mod inside a pack needs the author's permission (or a licence that allows it). \
             Check each one before you publish this pack.",
            dim("licence:")
        );
    }
    if !report.dropped.is_empty() {
        println!();
        println!(
            "{} {} file(s) couldn't be included and were left out:",
            report::paint("31;1", "[error]"),
            report.dropped.len()
        );
        for n in &report.dropped {
            println!("        {n}");
        }
    }
    report::print_notes(&ctx.take_notes());
    println!();
    super::save(ctx, &pack, &out)?;
    Ok(if report.dropped.is_empty() { 0 } else { 1 })
}

#[derive(Default)]
pub struct ConvertReport {
    pub linked: usize,
    pub overrides: Vec<String>,
    pub kept_urls: Vec<String>,
    pub dropped: Vec<String>,
    /// To CurseForge without an API key: nothing could be matched.
    pub no_key: bool,
}

fn fetch_all(ctx: &Ctx, pack: &Pack, idx: &[usize]) -> Vec<(usize, Result<Vec<u8>>)> {
    let p = ctx.net.monitor.progress("fetching files", idx.len());
    let r = idx
        .par_iter()
        .map(|&i| {
            let r = ctx.fetch(&pack.entries[i]);
            p.tick();
            (i, r)
        })
        .collect();
    p.finish();
    r
}

pub fn to_curseforge(ctx: &Ctx, pack: &mut Pack) -> Result<ConvertReport> {
    crate::analyze::resolve_curseforge(ctx, pack);
    let mut rep = ConvertReport::default();
    let todo: Vec<usize> = (0..pack.entries.len())
        .filter(|&i| pack.entries[i].source.curseforge.is_none())
        .collect();
    if !todo.is_empty() {
        ctx.net.monitor.status(&format!(
            "getting {} file(s) to fingerprint them for CurseForge...",
            todo.len()
        ));
    }
    let fetched = fetch_all(ctx, pack, &todo);
    ctx.net.check_cancel()?;
    let mut bytes_of = std::collections::HashMap::new();
    for (i, r) in fetched {
        match r {
            Ok(b) => {
                pack.entries[i].hashes.murmur2 = Some(crate::hash::curseforge_fingerprint(&b));
                bytes_of.insert(i, b);
            }
            Err(e) => rep.dropped.push(format!("{}: {e:#}", pack.entries[i].path)),
        }
    }
    let cf = ctx.cf();
    let mut matched = std::collections::HashMap::new();
    if cf.available() {
        let fps: Vec<u32> = bytes_of
            .keys()
            .filter_map(|&i| pack.entries[i].hashes.murmur2)
            .collect();
        match cf.fingerprints(&fps) {
            Ok(m) => matched = m,
            Err(e) => ctx.net_failed("CurseForge fingerprint lookup", &e),
        }
    } else {
        rep.no_key = true;
    }
    for (i, b) in bytes_of {
        let e = &mut pack.entries[i];
        // A disabled jar stays bundled: a manifest entry would switch it back on.
        let hit = e
            .hashes
            .murmur2
            .and_then(|fp| matched.get(&fp))
            .filter(|_| !e.is_disabled());
        match hit {
            Some(f) => {
                e.source.curseforge = Some(CurseForgeRef {
                    project_id: f.mod_id,
                    file_id: f.id,
                });
                e.bytes = None;
            }
            None => {
                rep.overrides.push(e.path.clone());
                e.bytes = Some(b);
            }
        }
    }
    let dropped: Vec<String> = rep
        .dropped
        .iter()
        .map(|d| d.split(':').next().unwrap_or("").to_string())
        .collect();
    pack.entries.retain(|e| !dropped.contains(&e.path));
    rep.linked = pack
        .entries
        .iter()
        .filter(|e| e.source.curseforge.is_some())
        .count();
    rep.overrides.sort();
    Ok(rep)
}

pub fn to_modrinth(ctx: &Ctx, pack: &mut Pack, keep_cf_urls: bool) -> Result<ConvertReport> {
    let unresolved = pack.entries.iter().filter(|e| e.unresolved).count();
    if unresolved > 0 && !ctx.cf().available() {
        bail!(
            "this CurseForge pack lists {unresolved} file(s) only by CurseForge id. Converting needs CURSEFORGE_API_KEY \
             to find out what they are. See the README for how to get a key."
        );
    }
    let a = analyze(
        ctx,
        pack,
        &Want {
            jars: Jars::Local,
            modrinth: true,
            curseforge: false,
        },
    );
    let mut rep = ConvertReport::default();
    let mut need_bytes = Vec::new();
    for i in 0..pack.entries.len() {
        let e = &mut pack.entries[i];
        if e.unresolved {
            rep.dropped.push(format!(
                "{}: CurseForge file could not be looked up",
                e.name
            ));
            continue;
        }
        let file = a.infos[i].mr.as_ref().and_then(|v| {
            e.hashes
                .sha1
                .as_ref()
                .and_then(|h| v.file_by_sha1(h))
                .cloned()
        });
        // CurseForge packs carry no side info; take it from Modrinth.
        if let Some(p) = &a.infos[i].mrp {
            if p.server_side == "unsupported" {
                e.env.server = crate::model::SideSupport::Unsupported;
            }
            if p.client_side == "unsupported" {
                e.env.client = crate::model::SideSupport::Unsupported;
            }
        }
        match file {
            Some(f) => {
                e.hashes.sha512 = Some(f.hashes.sha512.to_ascii_lowercase());
                e.size = Some(f.size);
                e.source.urls = vec![f.url];
                e.bytes = None;
                e.local = None;
                rep.linked += 1;
            }
            None => need_bytes.push(i),
        }
    }
    // Everything else needs its bytes: either to bundle it, or to compute sha512 for --keep-cf-urls.
    let to_get: Vec<usize> = need_bytes
        .iter()
        .copied()
        .filter(|&i| pack.entries[i].bytes.is_none())
        .collect();
    if !to_get.is_empty() {
        ctx.net.monitor.status(&format!(
            "getting {} file(s) that aren't on Modrinth...",
            to_get.len()
        ));
    }
    let mut no_dl = Vec::new();
    let fetched = fetch_all(ctx, pack, &to_get);
    ctx.net.check_cancel()?;
    for (i, r) in fetched {
        match r {
            Ok(b) => {
                let e = &mut pack.entries[i];
                let cf_url = e
                    .source
                    .urls
                    .iter()
                    .find(|u| crate::curseforge::is_cf_host(u))
                    .cloned();
                e.set_bytes_hashes(&b);
                match cf_url {
                    Some(u) if keep_cf_urls => {
                        e.source.urls = vec![u];
                        e.bytes = None;
                        e.local = None;
                        rep.kept_urls.push(e.path.clone());
                    }
                    _ => {
                        e.source.urls.clear();
                        e.bytes = Some(b);
                        rep.overrides.push(e.path.clone());
                    }
                }
            }
            Err(err) => {
                let e = &pack.entries[i];
                let hint = if e.source.curseforge.is_some() && e.source.urls.is_empty() {
                    " (the author only allows downloads through the CurseForge app; add it by hand)"
                        .to_string()
                } else {
                    String::new()
                };
                rep.dropped.push(format!("{}: {err:#}{hint}", e.path));
                no_dl.push(i);
            }
        }
    }
    for &i in &need_bytes {
        let e = &mut pack.entries[i];
        if e.bytes.is_some() && !rep.overrides.contains(&e.path) && !rep.kept_urls.contains(&e.path)
        {
            e.source.urls.clear();
            rep.overrides.push(e.path.clone());
        }
    }
    let mut idx = 0;
    pack.entries.retain(|e| {
        let keep = !no_dl.contains(&idx) && !e.unresolved;
        idx += 1;
        keep
    });
    rep.overrides.sort();
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Entry;
    use crate::net::Net;

    #[test]
    fn offline_to_curseforge_bundles_everything() {
        let ctx = Ctx::new(Net::disabled());
        let mut p = Pack::new(Format::Modrinth);
        p.name = "x".into();
        p.minecraft = "1.21.1".into();
        let mut e = Entry::new("mods/a.jar");
        e.bytes = Some(b"abc".to_vec());
        e.set_bytes_hashes(b"abc");
        p.entries.push(e);
        let rep = to_curseforge(&ctx, &mut p).unwrap();
        assert_eq!(rep.linked, 0);
        assert_eq!(rep.overrides, vec!["mods/a.jar".to_string()]);
        let fetch = |_: &Entry| -> Result<Vec<u8>> { bail!("no") };
        let (bytes, _) = crate::pack::cfzip::write(&p, &fetch).unwrap();
        let back = crate::pack::read_bytes(&bytes).unwrap();
        assert_eq!(back.format, Format::CurseForge);
        assert!(
            back.entries
                .iter()
                .any(|e| e.path == "mods/a.jar" && e.bytes.is_some())
        );
    }

    #[test]
    fn cf_without_key_refuses() {
        let ctx = Ctx::new(Net::disabled());
        let mut p = crate::pack::cfzip::parse_manifest(
            r#"{"minecraft":{"version":"1.20.1","modLoaders":[{"id":"forge-47.2.0","primary":true}]},
               "name":"n","files":[{"projectID":1,"fileID":2,"required":true}]}"#,
        )
        .unwrap();
        let err = to_modrinth(&ctx, &mut p, false).err().unwrap().to_string();
        assert!(err.contains("CURSEFORGE_API_KEY"));
    }

    #[test]
    fn local_files_go_to_overrides_offline() {
        let ctx = Ctx::new(Net::disabled());
        let mut p = Pack::new(Format::Folder);
        p.minecraft = "1.21.1".into();
        let mut e = Entry::new("mods/own.jar");
        e.bytes = Some(b"own".to_vec());
        e.set_bytes_hashes(b"own");
        p.entries.push(e);
        let rep = to_modrinth(&ctx, &mut p, false).unwrap();
        assert_eq!(rep.overrides, vec!["mods/own.jar".to_string()]);
        let fetch = |_: &Entry| -> Result<Vec<u8>> { bail!("no") };
        let (bytes, _) = crate::pack::mrpack::write(&p, &fetch).unwrap();
        let back = crate::pack::read_bytes(&bytes).unwrap();
        assert!(back.entries[0].bytes.is_some());
    }
}
