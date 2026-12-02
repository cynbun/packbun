//! Gathers what we can learn about each entry: jar metadata, the Modrinth
//! version and project, the CurseForge file and mod. Commands ask for the
//! parts they need; anything that can't be fetched becomes a note.

use crate::curseforge::{self, CurseForge};
use crate::meta::{Detected, ModMeta};
use crate::model::{CurseForgeRef, Entry, Kind, ModrinthRef, Pack};
use crate::modrinth::{Modrinth, Project, Version};
use crate::net::Net;
use rayon::prelude::*;
use std::sync::Mutex;

pub struct Ctx {
    pub net: Net,
    notes: Mutex<Vec<String>>,
}

impl Ctx {
    pub fn new(net: Net) -> Ctx {
        Ctx {
            net,
            notes: Mutex::new(Vec::new()),
        }
    }
    pub fn mr(&self) -> Modrinth<'_> {
        Modrinth::new(&self.net)
    }
    pub fn cf(&self) -> CurseForge<'_> {
        CurseForge::new(&self.net)
    }
    pub fn note(&self, n: impl Into<String>) {
        let n = n.into();
        if let Ok(mut v) = self.notes.lock()
            && !v.contains(&n)
        {
            v.push(n);
        }
    }
    pub fn take_notes(&self) -> Vec<String> {
        self.notes
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
    /// Notes a failed online step, with a gentler line for offline mode.
    pub fn net_failed(&self, what: &str, e: &anyhow::Error) {
        if matches!(
            e.downcast_ref::<crate::net::NetError>(),
            Some(crate::net::NetError::Offline)
        ) {
            self.note(format!("{what} skipped (offline)"));
        } else {
            self.note(format!("{what} failed: {e:#}"));
        }
    }

    /// Bytes for an entry: in the pack, on disk, in the cache, or downloaded.
    pub fn fetch(&self, e: &Entry) -> anyhow::Result<Vec<u8>> {
        self.net.check_cancel()?;
        if let Some(b) = e.local_bytes()? {
            return Ok(b);
        }
        if let Some(h) = &e.hashes.sha1
            && let Some(b) = self.net.cached_file(h)
        {
            return Ok(b);
        }
        let Some(url) = e.source.urls.first() else {
            if e.unresolved {
                anyhow::bail!("{} is only a CurseForge id; {}", e.name, curseforge::NO_KEY);
            }
            anyhow::bail!("{} has no download link and isn't in the pack", e.path);
        };
        let mut last = None;
        for u in std::iter::once(url).chain(e.source.urls.iter().skip(1)) {
            match self.net.download(u, e.hashes.sha1.as_deref()) {
                Ok(b) => return Ok(b),
                Err(err) if crate::net::is_cancelled(&err) => return Err(err),
                Err(err) => last = Some(err),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("download failed")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jars {
    /// Only what's in the pack or on disk.
    Local,
    /// Also files already in the download cache.
    Cached,
    /// Download what's missing.
    Download,
}

pub struct Want {
    pub jars: Jars,
    pub modrinth: bool,
    pub curseforge: bool,
}

impl Want {
    pub fn lookups() -> Want {
        Want {
            jars: Jars::Cached,
            modrinth: true,
            curseforge: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Info {
    pub meta: Option<Detected>,
    pub mr: Option<Version>,
    pub mrp: Option<Project>,
    pub cf: Option<curseforge::File>,
    pub cfm: Option<curseforge::Mod>,
}

pub struct Analysis {
    pub infos: Vec<Info>,
}

/// Resolves CurseForge manifest ids into real files when a key is set.
pub fn resolve_curseforge(ctx: &Ctx, pack: &mut Pack) {
    let n = pack.entries.iter().filter(|e| e.unresolved).count();
    if n == 0 {
        return;
    }
    if !ctx.cf().available() {
        ctx.note(format!(
            "{n} CurseForge file(s) are only ids in the manifest and can't be checked. {}",
            curseforge::NO_KEY
        ));
        return;
    }
    match crate::pack::cfzip::resolve(pack, &ctx.cf()) {
        Ok(notes) => notes.into_iter().for_each(|n| ctx.note(n)),
        Err(e) => ctx.net_failed("looking up CurseForge files", &e),
    }
}

/// entry index, metadata, fingerprint, error
type JarResult = (usize, Option<Detected>, Option<u32>, Option<String>);

pub fn analyze(ctx: &Ctx, pack: &mut Pack, want: &Want) -> Analysis {
    resolve_curseforge(ctx, pack);
    let mut infos = vec![Info::default(); pack.entries.len()];

    // Jar metadata.
    let jars = if ctx.net.offline && want.jars == Jars::Download {
        Jars::Cached
    } else {
        want.jars
    };
    let todo: Vec<usize> = (0..pack.entries.len())
        .filter(|&i| pack.entries[i].kind == Kind::Mod)
        .collect();
    let need_download = todo
        .iter()
        .filter(|&&i| {
            let e = &pack.entries[i];
            !e.has_local()
                && e.hashes.sha1.as_ref().is_none_or(|h| {
                    crate::meta::cached(h).is_none() && ctx.net.cached_file(h).is_none()
                })
        })
        .count();
    if jars == Jars::Download && need_download > 0 {
        ctx.net.monitor.status(&format!(
            "fetching {need_download} jar(s) to read their metadata (cached for next time)..."
        ));
    }
    let progress = ctx.net.monitor.progress("reading jars", todo.len());
    let results: Vec<JarResult> = todo
        .par_iter()
        .map(|&i| {
            let e = &pack.entries[i];
            let sha = e.hashes.sha1.clone().unwrap_or_default();
            let got = if let Some(d) = (!sha.is_empty())
                .then(|| crate::meta::cached(&sha))
                .flatten()
                && e.hashes.murmur2.is_some()
            {
                Ok(Some((d, None)))
            } else {
                let bytes = match jars {
                    Jars::Local => e.local_bytes(),
                    Jars::Cached => e.local_bytes().map(|b| {
                        b.or_else(|| e.hashes.sha1.as_ref().and_then(|h| ctx.net.cached_file(h)))
                    }),
                    Jars::Download => {
                        if e.unresolved {
                            Ok(None)
                        } else {
                            ctx.fetch(e).map(Some)
                        }
                    }
                };
                bytes.map(|b| {
                    b.map(|b| {
                        let sha = if sha.is_empty() {
                            crate::hash::sha1(&b)
                        } else {
                            sha.clone()
                        };
                        (
                            crate::meta::inspect_cached(&sha, &b),
                            Some(crate::hash::curseforge_fingerprint(&b)),
                        )
                    })
                })
            };
            progress.tick();
            match got {
                Ok(Some((d, fp))) => (i, Some(d), fp, None),
                Ok(None) => (i, None, None, None),
                Err(err) => (i, None, None, Some(format!("{}: {err:#}", e.file_name()))),
            }
        })
        .collect();
    progress.finish();
    let mut failed = Vec::new();
    for (i, d, fp, err) in results {
        infos[i].meta = d;
        if let Some(fp) = fp {
            pack.entries[i].hashes.murmur2.get_or_insert(fp);
        }
        if let Some(e) = err {
            failed.push(e);
        }
    }
    if !failed.is_empty() {
        let shown: Vec<&String> = failed.iter().take(3).collect();
        ctx.note(format!(
            "couldn't read {} jar(s), so their metadata wasn't checked: {}{}",
            failed.len(),
            shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("; "),
            if failed.len() > 3 { "; ..." } else { "" }
        ));
    }

    // Modrinth.
    if want.modrinth {
        ctx.net.monitor.hint("looking files up on Modrinth");
        let hashes: Vec<String> = pack
            .entries
            .iter()
            .filter_map(|e| e.hashes.sha1.clone())
            .collect();
        match ctx.mr().versions_by_sha1(&hashes) {
            Ok(map) => {
                for (i, e) in pack.entries.iter_mut().enumerate() {
                    if let Some(v) = e
                        .hashes
                        .sha1
                        .as_ref()
                        .and_then(|h| map.get(&h.to_ascii_lowercase()))
                    {
                        if e.source.modrinth.is_none() {
                            e.source.modrinth = Some(ModrinthRef {
                                project_id: v.project_id.clone(),
                                version_id: v.id.clone(),
                            });
                        }
                        infos[i].mr = Some(v.clone());
                    }
                }
            }
            Err(e) => ctx.net_failed("Modrinth hash lookup", &e),
        }
        let ids: Vec<String> = infos
            .iter()
            .filter_map(|i| i.mr.as_ref().map(|v| v.project_id.clone()))
            .collect();
        if !ids.is_empty() {
            match ctx.mr().projects(&ids) {
                Ok(map) => {
                    for (i, info) in infos.iter_mut().enumerate() {
                        if let Some(p) = info.mr.as_ref().and_then(|v| map.get(&v.project_id)) {
                            if pack.entries[i].page.is_none() {
                                pack.entries[i].page = Some(p.page());
                            }
                            info.mrp = Some(p.clone());
                        }
                    }
                }
                Err(e) => ctx.net_failed("Modrinth project lookup", &e),
            }
        }
    }

    // CurseForge.
    if want.curseforge {
        let cf = ctx.cf();
        ctx.net.monitor.hint("looking files up on CurseForge");
        if !cf.available() {
            let unmatched = infos.iter().filter(|i| i.mr.is_none()).count();
            if unmatched > 0 {
                ctx.note(format!(
                    "{unmatched} file(s) aren't on Modrinth and weren't looked up on CurseForge. {}",
                    curseforge::NO_KEY
                ));
            }
        } else {
            let file_ids: Vec<u64> = pack
                .entries
                .iter()
                .filter_map(|e| e.source.curseforge.as_ref().map(|r| r.file_id))
                .collect();
            let fps: Vec<u32> = pack
                .entries
                .iter()
                .enumerate()
                .filter(|(i, e)| e.source.curseforge.is_none() && infos[*i].mr.is_none())
                .filter_map(|(_, e)| e.hashes.murmur2)
                .collect();
            let mut by_id = std::collections::HashMap::new();
            if !file_ids.is_empty() {
                match cf.files(&file_ids) {
                    Ok(m) => by_id = m,
                    Err(e) => ctx.net_failed("CurseForge file lookup", &e),
                }
            }
            let mut by_fp = std::collections::HashMap::new();
            if !fps.is_empty() {
                match cf.fingerprints(&fps) {
                    Ok(m) => by_fp = m,
                    Err(e) => ctx.net_failed("CurseForge fingerprint lookup", &e),
                }
            }
            for (i, e) in pack.entries.iter_mut().enumerate() {
                let f = match &e.source.curseforge {
                    Some(r) => by_id.get(&r.file_id).cloned(),
                    None => e.hashes.murmur2.and_then(|fp| by_fp.get(&fp).cloned()),
                };
                if let Some(f) = f {
                    if e.source.curseforge.is_none() {
                        e.source.curseforge = Some(CurseForgeRef {
                            project_id: f.mod_id,
                            file_id: f.id,
                        });
                    }
                    infos[i].cf = Some(f);
                }
            }
            let mod_ids: Vec<u64> = infos
                .iter()
                .filter_map(|i| i.cf.as_ref().map(|f| f.mod_id))
                .collect();
            if !mod_ids.is_empty() {
                match cf.mods(&mod_ids) {
                    Ok(map) => {
                        for (i, info) in infos.iter_mut().enumerate() {
                            if let Some(m) = info.cf.as_ref().and_then(|f| map.get(&f.mod_id)) {
                                if pack.entries[i].page.is_none() && !m.links.website_url.is_empty()
                                {
                                    pack.entries[i].page = Some(m.links.website_url.clone());
                                }
                                info.cfm = Some(m.clone());
                            }
                        }
                    }
                    Err(e) => ctx.net_failed("CurseForge project lookup", &e),
                }
            }
        }
    }

    // Fill in the MC version from Modrinth when the folder didn't tell us.
    if pack.minecraft.is_empty() && pack.origin.is_some() {
        let mut counts: std::collections::HashMap<&str, usize> = Default::default();
        for i in &infos {
            for g in i.mr.iter().flat_map(|v| v.game_versions.iter()) {
                *counts.entry(g.as_str()).or_default() += 1;
            }
        }
        if let Some((v, _)) = counts.into_iter().max_by_key(|(_, n)| *n) {
            pack.minecraft = v.to_string();
            ctx.note(format!("Minecraft version not stated in the pack; going with {v} from Modrinth data. Pass --mc to override."));
        }
    }

    Analysis { infos }
}

impl Analysis {
    pub fn meta<'a>(&'a self, pack: &Pack, i: usize) -> Option<&'a ModMeta> {
        self.infos[i].meta.as_ref()?.for_loader(pack.loader)
    }

    pub fn name(&self, pack: &Pack, i: usize) -> String {
        let info = &self.infos[i];
        if let Some(p) = &info.mrp {
            return p.title.clone();
        }
        if let Some(m) = &info.cfm {
            return m.name.clone();
        }
        if let Some(m) = self.meta(pack, i).or_else(|| match &info.meta {
            Some(Detected::Mod(m)) => m.first(),
            _ => None,
        }) && !m.name.is_empty()
        {
            return m.name.clone();
        }
        display_file_name(&pack.entries[i])
    }

    /// Link to the project's icon.
    pub fn icon(&self, i: usize) -> Option<String> {
        let info = &self.infos[i];
        info.mrp
            .as_ref()
            .and_then(|p| p.icon_url.clone())
            .or_else(|| info.cfm.as_ref().and_then(|m| m.icon()))
    }

    pub fn version(&self, pack: &Pack, i: usize) -> String {
        let info = &self.infos[i];
        if let Some(v) = &info.mr {
            return v.version_number.clone();
        }
        if let Some(m) = self.meta(pack, i)
            && !m.version.is_empty()
        {
            return m.version.clone();
        }
        if let Some(f) = &info.cf {
            return f.display_name.clone();
        }
        String::new()
    }

    /// Every id this entry is known by: jar mod ids, slugs, a file name guess.
    /// Aliases from `provides` are left out on purpose.
    pub fn ids(&self, pack: &Pack, i: usize) -> Vec<String> {
        let info = &self.infos[i];
        let mut out = Vec::new();
        if let Some(Detected::Mod(metas)) = &info.meta {
            // Not `provides`: Sodium provides "indium", which would trip the rules.
            for m in metas {
                out.push(m.id.clone());
            }
        }
        if let Some(p) = &info.mrp {
            out.push(p.slug.clone());
            out.push(p.id.clone());
        }
        if let Some(m) = &info.cfm {
            out.push(m.slug.clone());
        }
        if out.is_empty() {
            out.push(guess_id(pack.entries[i].file_name()));
        }
        out.retain(|s| !s.is_empty());
        out.sort();
        out.dedup();
        out
    }

    /// Side support from Modrinth project data, falling back to the pack's env.
    pub fn client_only(&self, pack: &Pack, i: usize) -> bool {
        let e = &pack.entries[i];
        if e.env.client_only() {
            return true;
        }
        if let Some(p) = &self.infos[i].mrp {
            return p.server_side == "unsupported";
        }
        if let Some(m) = self.meta(pack, i) {
            return m.env == crate::meta::JarEnv::Client;
        }
        if let Some(f) = &self.infos[i].cf {
            let client = f.game_versions.iter().any(|g| g == "Client");
            let server = f.game_versions.iter().any(|g| g == "Server");
            if client && !server {
                return true;
            }
            if server {
                return false;
            }
        }
        crate::rules::is_client_only(&self.ids(pack, i))
    }
}

pub fn display_file_name(e: &Entry) -> String {
    let n = e.file_name();
    let n = n.strip_suffix(".disabled").unwrap_or(n);
    n.strip_suffix(".jar")
        .or_else(|| n.strip_suffix(".zip"))
        .unwrap_or(n)
        .to_string()
}

/// `sodium-fabric-0.6.0+mc1.21.1.jar` -> `sodium`
pub fn guess_id(file: &str) -> String {
    let stem = file.to_ascii_lowercase();
    let stem = stem.strip_suffix(".disabled").unwrap_or(&stem);
    let stem = stem
        .strip_suffix(".jar")
        .or_else(|| stem.strip_suffix(".zip"))
        .unwrap_or(stem);
    let parts: Vec<&str> = stem.split(['-', '_', '+', ' ']).collect();
    let mut keep = Vec::new();
    for p in parts {
        let starts_digit = p.chars().next().is_some_and(|c| c.is_ascii_digit());
        let loaderish = matches!(
            p,
            "fabric" | "forge" | "neoforge" | "quilt" | "mc" | "universal" | "all" | "common"
        ) || (p.starts_with("mc")
            && p[2..].starts_with(|c: char| c.is_ascii_digit()))
            || (p.starts_with('v') && p[1..].starts_with(|c: char| c.is_ascii_digit()));
        if starts_digit || loaderish {
            break;
        }
        keep.push(p);
    }
    if keep.is_empty() {
        stem.to_string()
    } else {
        keep.join("-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_ids_from_file_names() {
        assert_eq!(guess_id("sodium-fabric-0.6.0+mc1.21.1.jar"), "sodium");
        assert_eq!(guess_id("lithium-fabric-0.13.1.jar"), "lithium");
        assert_eq!(guess_id("ferritecore-7.0.0-fabric.jar"), "ferritecore");
        assert_eq!(
            guess_id("entityculling-fabric-1.7.2-mc1.21.jar"),
            "entityculling"
        );
        assert_eq!(guess_id("create-1.20.1-0.5.1.f.jar"), "create");
        assert_eq!(
            guess_id("journeymap-1.21.1-6.0.0-neoforge.jar"),
            "journeymap"
        );
        assert_eq!(
            guess_id("Xaeros_Minimap_24.5.0_Fabric_1.21.jar"),
            "xaeros-minimap"
        );
    }
}
