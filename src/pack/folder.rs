//! Instance folders: a plain `.minecraft`-style folder, a Prism/MultiMC
//! instance (with `.minecraft/` or `minecraft/` inside), a CurseForge app
//! instance, or an unpacked .mrpack / CurseForge pack.

use super::{Fetch, is_content_file, push_override, safe_path};
use crate::model::{CurseForgeRef, Entry, Format, Kind, Loader, OverrideSide, Pack, SideSupport};
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Folders under the game dir that get carried as overrides.
const OVERRIDE_DIRS: &[&str] = &[
    "config",
    "defaultconfigs",
    "kubejs",
    "scripts",
    "global_packs",
    "openloader",
    "resources",
    "datapacks",
    "patchouli_books",
];
const OVERRIDE_FILES: &[&str] = &["options.txt"];

/// The folder that holds mods/, config/ and so on.
pub fn game_root(dir: &Path) -> PathBuf {
    for sub in [".minecraft", "minecraft"] {
        let p = dir.join(sub);
        if p.is_dir() {
            return p;
        }
    }
    dir.to_path_buf()
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        // file_type doesn't follow symlinks, so a link loop can't recurse forever.
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk(&p, base, out);
        } else if let Ok(rel) = p.strip_prefix(base) {
            let rel = rel.to_string_lossy().replace('\\', "/");
            if let Some(rel) = safe_path(&rel) {
                out.push((rel, p));
            }
        }
    }
}

pub fn read(dir: &Path) -> Result<Pack> {
    // Unpacked pack sources.
    if dir.join("modrinth.index.json").is_file() {
        return read_unpacked_mrpack(dir);
    }
    if dir.join("manifest.json").is_file() && dir.join("overrides").is_dir() {
        return read_unpacked_cf(dir);
    }
    let root = game_root(dir);
    let mut pack = Pack::new(Format::Folder);
    read_instance_meta(dir, &mut pack);
    let cf_files = read_curseforge_instance(dir, &mut pack);

    let mut content = Vec::new();
    for sub in ["mods", "resourcepacks", "shaderpacks"] {
        let Ok(rd) = std::fs::read_dir(root.join(sub)) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let rel = format!("{sub}/{}", e.file_name().to_string_lossy());
            if is_content_file(&rel) {
                content.push((rel, p));
            }
        }
    }
    content.sort();
    let entries: Vec<Result<Entry>> = content
        .par_iter()
        .map(|(rel, p)| {
            let bytes = std::fs::read(p).with_context(|| format!("can't read {}", p.display()))?;
            let mut e = Entry::new(rel.clone());
            e.set_bytes_hashes(&bytes);
            e.local = Some(p.clone());
            if e.kind == Kind::Mod {
                crate::meta::inspect_cached(e.hashes.sha1.as_deref().unwrap_or(""), &bytes);
            }
            if let Some(r) = cf_files.get(e.file_name()) {
                e.source.curseforge = Some(r.clone());
            }
            Ok(e)
        })
        .collect();
    for e in entries {
        pack.entries.push(e?);
    }

    let mut files = Vec::new();
    for d in OVERRIDE_DIRS {
        walk(&root.join(d), &root, &mut files);
    }
    // Unzipped resource packs, shader settings files (.txt) and the like.
    for d in ["resourcepacks", "shaderpacks"] {
        let mut extra = Vec::new();
        walk(&root.join(d), &root, &mut extra);
        files.extend(extra.into_iter().filter(|(rel, _)| !is_content_file(rel)));
    }
    for f in OVERRIDE_FILES {
        let p = root.join(f);
        if p.is_file() {
            files.push((f.to_string(), p));
        }
    }
    for (rel, p) in files {
        let bytes = std::fs::read(&p).with_context(|| format!("can't read {}", p.display()))?;
        pack.overrides.push(crate::model::OverrideFile {
            path: rel,
            side: OverrideSide::Both,
            bytes,
        });
    }
    if pack.minecraft.is_empty() || pack.loader == Loader::Vanilla {
        // Some launchers (the Modrinth App) keep this in a database of their own.
        // The game writes it into its log at every start.
        let log = crate::launchers::from_log(&root.join("logs/latest.log"));
        guess_platform(&mut pack, log);
    }
    pack.seen = pack
        .entries
        .iter()
        .map(|e| e.path.clone())
        .chain(pack.overrides.iter().map(|o| o.path.clone()))
        .collect();
    Ok(pack)
}

/// Prism / MultiMC `mmc-pack.json` and `instance.cfg`.
fn read_instance_meta(dir: &Path, pack: &mut Pack) {
    if let Ok(text) = std::fs::read_to_string(dir.join("instance.cfg")) {
        for line in text.lines() {
            if let Some(n) = line.strip_prefix("name=") {
                pack.name = n.trim().to_string();
            }
        }
    }
    let Ok(text) = std::fs::read_to_string(dir.join("mmc-pack.json")) else {
        return;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    for c in v["components"].as_array().into_iter().flatten() {
        let uid = c["uid"].as_str().unwrap_or("");
        let ver = c["version"].as_str().unwrap_or("").to_string();
        let loader = match uid {
            "net.minecraft" => {
                pack.minecraft = ver;
                continue;
            }
            "net.fabricmc.fabric-loader" => Loader::Fabric,
            "org.quiltmc.quilt-loader" => Loader::Quilt,
            "net.minecraftforge" => Loader::Forge,
            "net.neoforged" => Loader::NeoForge,
            _ => continue,
        };
        pack.loader = loader;
        pack.loader_version = ver;
    }
}

/// CurseForge app instances keep `minecraftinstance.json` with the loader and
/// the CurseForge ids of installed files.
fn read_curseforge_instance(dir: &Path, pack: &mut Pack) -> HashMap<String, CurseForgeRef> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(dir.join("minecraftinstance.json")) else {
        return out;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    if pack.name.is_empty() {
        pack.name = v["name"].as_str().unwrap_or("").to_string();
    }
    if pack.minecraft.is_empty() {
        pack.minecraft = v["gameVersion"].as_str().unwrap_or("").to_string();
    }
    if let Some(id) = v["baseModLoader"]["name"].as_str()
        && let Some((name, ver)) = id.split_once('-')
        && let Some(l) = Loader::parse(name)
    {
        pack.loader = l;
        pack.loader_version = ver.to_string();
    }
    for a in v["installedAddons"].as_array().into_iter().flatten() {
        let (Some(pid), Some(fid), Some(name)) = (
            a["addonID"].as_u64(),
            a["installedFile"]["id"].as_u64(),
            a["installedFile"]["fileName"].as_str(),
        ) else {
            continue;
        };
        out.insert(
            name.to_string(),
            CurseForgeRef {
                project_id: pid,
                file_id: fid,
            },
        );
    }
    out
}

/// Works out loader and MC version from the jars when the folder doesn't say.
/// `log` is what the last game log says. It may be from before an upgrade, so
/// its version only counts when it fits the mods.
pub fn guess_platform(pack: &mut Pack, log: (Option<String>, Option<Loader>)) {
    let mut loader_votes: HashMap<Loader, usize> = HashMap::new();
    let mut ranges = Vec::new();
    for e in pack
        .entries
        .iter()
        .filter(|e| e.kind == Kind::Mod && !e.is_disabled())
    {
        let Some(sha) = &e.hashes.sha1 else { continue };
        let Some(crate::meta::Detected::Mod(metas)) = crate::meta::cached(sha) else {
            continue;
        };
        for m in &metas {
            *loader_votes.entry(m.loader).or_default() += 1;
        }
        if let Some(m) = metas.first()
            && let Some(d) = m.deps.iter().find(|d| d.id == "minecraft")
        {
            ranges.push(d.clone());
        }
    }
    let guess = guess_mc(&ranges, log.0.as_deref());
    if pack.loader == Loader::Vanilla
        && let Some(l) = log.1
        && log.0.is_some()
        && guess == log.0
    {
        // Fabric mods run on Quilt too; only the log knows which one it was.
        pack.loader = l;
    }
    if pack.loader == Loader::Vanilla
        && let Some((l, _)) = loader_votes
            .iter()
            .max_by_key(|(l, n)| (**n, matches!(l, Loader::NeoForge | Loader::Forge)))
    {
        pack.loader = *l;
    }
    if pack.minecraft.is_empty()
        && let Some(v) = guess
    {
        pack.minecraft = v;
    }
}

/// "1.20.1", or the year numbering that came after it: "26.3", "27.1.2"...
fn is_mc_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    let numbers = parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()));
    let first: u32 = parts[0].parse().unwrap_or(0);
    numbers && (2..=3).contains(&parts.len()) && (first == 1 || (26..100).contains(&first))
}

/// Picks the MC version that satisfies the most `minecraft` dependency ranges.
/// `played` (from the game log) wins when no other version fits better.
pub fn guess_mc(ranges: &[crate::meta::Dependency], played: Option<&str>) -> Option<String> {
    let mut candidates: HashMap<String, usize> = HashMap::new();
    for d in ranges {
        for r in &d.ranges {
            for tok in r.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
                let tok = tok.trim_matches('.');
                if is_mc_version(tok) {
                    *candidates.entry(tok.to_string()).or_default() += 1;
                }
            }
        }
    }
    let fits = |c: &str| ranges.iter().filter(|d| d.matches(c)).count();
    if let Some(p) = played
        && candidates.keys().all(|c| fits(c) <= fits(p))
    {
        return Some(p.to_string());
    }
    candidates
        .iter()
        .map(|(c, mentions)| (fits(c), *mentions, c.clone()))
        .max_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(crate::version::compare(&a.2, &b.2))
        })
        .map(|(_, _, c)| c)
}

fn read_unpacked_mrpack(dir: &Path) -> Result<Pack> {
    let text = std::fs::read_to_string(dir.join("modrinth.index.json"))
        .context("can't read modrinth.index.json")?;
    let mut pack = super::mrpack::parse_index(text.trim_start_matches('\u{feff}'))?;
    for (sub, side) in [
        ("overrides", OverrideSide::Both),
        ("client-overrides", OverrideSide::Client),
        ("server-overrides", OverrideSide::Server),
    ] {
        let base = dir.join(sub);
        let mut files = Vec::new();
        walk(&base, &base, &mut files);
        for (rel, p) in files {
            let bytes = std::fs::read(&p).with_context(|| format!("can't read {}", p.display()))?;
            push_override(&mut pack, rel, bytes, side);
        }
    }
    Ok(pack)
}

fn read_unpacked_cf(dir: &Path) -> Result<Pack> {
    let text =
        std::fs::read_to_string(dir.join("manifest.json")).context("can't read manifest.json")?;
    let mut pack = super::cfzip::parse_manifest(text.trim_start_matches('\u{feff}'))?;
    let base = dir.join("overrides");
    let mut files = Vec::new();
    walk(&base, &base, &mut files);
    for (rel, p) in files {
        let bytes = std::fs::read(&p).with_context(|| format!("can't read {}", p.display()))?;
        push_override(&mut pack, rel, bytes, OverrideSide::Both);
    }
    Ok(pack)
}

fn wanted(e: &Entry, side: Option<OverrideSide>) -> bool {
    match side {
        Some(OverrideSide::Server) => e.env.server != SideSupport::Unsupported,
        Some(OverrideSide::Client) | None => e.env.client != SideSupport::Unsupported,
        Some(OverrideSide::Both) => true,
    }
}

fn get_bytes(e: &Entry, fetch: Fetch) -> Result<Vec<u8>> {
    match e.local_bytes()? {
        Some(b) => Ok(b),
        None => fetch(e),
    }
}

/// Writes the pack out as a game folder. `side` picks client or server files.
pub fn write(
    pack: &Pack,
    out: &Path,
    side: Option<OverrideSide>,
    fetch: Fetch,
) -> Result<Vec<String>> {
    write_steps(pack, out, side, fetch, &|| Ok(()))
}

/// Same, calling `step` before each file. An error from it stops the writing.
pub fn write_steps(
    pack: &Pack,
    out: &Path,
    side: Option<OverrideSide>,
    fetch: Fetch,
    step: &(dyn Fn() -> Result<()> + Sync),
) -> Result<Vec<String>> {
    std::fs::create_dir_all(out).with_context(|| format!("can't create {}", out.display()))?;
    let todo: Vec<&Entry> = pack.entries.iter().filter(|e| wanted(e, side)).collect();
    let skipped = pack.entries.len() - todo.len();
    let results: Vec<Result<()>> = todo
        .par_iter()
        .map(|e| {
            step()?;
            let bytes = get_bytes(e, fetch).with_context(|| format!("getting {}", e.path))?;
            crate::net::write_atomic(&out.join(&e.path), &bytes)
        })
        .collect();
    let mut errors = Vec::new();
    for r in results {
        if let Err(e) = r {
            errors.push(format!("{e:#}"));
        }
    }
    let side = side.unwrap_or(OverrideSide::Client);
    for o in &pack.overrides {
        if o.side == OverrideSide::Both || o.side == side {
            step()?;
            crate::net::write_atomic(&out.join(&o.path), &o.bytes)?;
        }
    }
    if !errors.is_empty() {
        anyhow::bail!(
            "{} file(s) failed:\n  {}",
            errors.len(),
            errors.join("\n  ")
        );
    }
    let mut notes = Vec::new();
    if skipped > 0 {
        notes.push(format!(
            "{skipped} file(s) not used on this side were left out"
        ));
    }
    Ok(notes)
}

/// Applies changes to the folder the pack was read from: deletes files that
/// were there then and are no longer in the pack, and writes new ones. Files
/// that appeared since are left alone.
pub fn sync_in_place(pack: &Pack, fetch: Fetch) -> Result<Vec<String>> {
    let origin = pack
        .origin
        .as_ref()
        .context("pack has no source folder to update")?;
    let root = game_root(origin);
    let keep: std::collections::HashSet<&str> = pack
        .entries
        .iter()
        .map(|e| e.path.as_str())
        .chain(pack.overrides.iter().map(|o| o.path.as_str()))
        .collect();
    let mut notes = Vec::new();
    // Write everything new first, so a failed download leaves the old files alone.
    let todo: Vec<&Entry> = pack
        .entries
        .iter()
        .filter(|e| {
            let dest = root.join(&e.path);
            !(dest.is_file() && e.local.as_deref() == Some(dest.as_path()))
        })
        .collect();
    let fetched: Vec<Result<(&Entry, Vec<u8>)>> = todo
        .par_iter()
        .map(|e| {
            get_bytes(e, fetch)
                .with_context(|| format!("getting {}", e.path))
                .map(|b| (*e, b))
        })
        .collect();
    let mut ready = Vec::new();
    for r in fetched {
        ready.push(r?);
    }
    for (e, bytes) in ready {
        crate::net::write_atomic(&root.join(&e.path), &bytes)?;
        notes.push(format!("wrote {}", e.path));
    }
    for rel in pack.seen.iter().filter(|p| !keep.contains(p.as_str())) {
        let p = root.join(rel);
        if p.is_file() {
            std::fs::remove_file(&p).with_context(|| format!("can't delete {}", p.display()))?;
            notes.push(format!("deleted {rel}"));
        }
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::tests::make_jar;

    #[test]
    fn reads_prism_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let inst = tmp.path();
        std::fs::write(
            inst.join("instance.cfg"),
            "InstanceType=OneSix\nname=My Prism Pack\n",
        )
        .unwrap();
        std::fs::write(
            inst.join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.21.1"},
                {"uid":"net.fabricmc.fabric-loader","version":"0.16.9"}],"formatVersion":1}"#,
        )
        .unwrap();
        let mc = inst.join(".minecraft");
        std::fs::create_dir_all(mc.join("mods")).unwrap();
        std::fs::create_dir_all(mc.join("config")).unwrap();
        std::fs::create_dir_all(mc.join("saves/world")).unwrap();
        let jar = make_jar(&[(
            "fabric.mod.json",
            r#"{"schemaVersion":1,"id":"demo","version":"1.0","depends":{"minecraft":"~1.21"}}"#,
        )]);
        std::fs::write(mc.join("mods/demo.jar"), &jar).unwrap();
        std::fs::write(mc.join("mods/off.jar.disabled"), &jar).unwrap();
        std::fs::write(mc.join("config/demo.json"), "{}").unwrap();
        std::fs::write(mc.join("saves/world/level.dat"), "x").unwrap();
        std::fs::create_dir_all(mc.join("resourcepacks/loose/assets")).unwrap();
        std::fs::write(mc.join("resourcepacks/loose/pack.mcmeta"), "{}").unwrap();
        let p = read(inst).unwrap();
        assert_eq!(p.name, "My Prism Pack");
        assert_eq!(p.minecraft, "1.21.1");
        assert_eq!(p.loader, Loader::Fabric);
        assert_eq!(p.entries.len(), 2);
        assert!(p.entries.iter().any(|e| e.is_disabled()));
        assert_eq!(p.overrides.len(), 2, "saves must not be picked up");
        assert!(p.overrides.iter().any(|o| o.path == "config/demo.json"));
        assert!(
            p.overrides
                .iter()
                .any(|o| o.path == "resourcepacks/loose/pack.mcmeta")
        );
    }

    #[test]
    fn guesses_platform_from_jars() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("mods")).unwrap();
        for (i, range) in ["[1.20.1,1.20.2)", "[1.20,1.21)", "1.20.1"]
            .iter()
            .enumerate()
        {
            let toml = format!(
                "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\n[[mods]]\nmodId=\"m{i}\"\nversion=\"1\"\n\
                 [[dependencies.m{i}]]\nmodId=\"minecraft\"\ntype=\"required\"\nversionRange=\"{range}\"\n"
            );
            let jar = make_jar(&[("META-INF/mods.toml", &toml)]);
            std::fs::write(tmp.path().join(format!("mods/m{i}.jar")), jar).unwrap();
        }
        let p = read(tmp.path()).unwrap();
        assert_eq!(p.loader, Loader::Forge);
        assert_eq!(p.minecraft, "1.20.1");
    }

    /// A folder of Fabric mods that ask for these Minecraft versions, and
    /// what it is read as. `log` is the first line of logs/latest.log.
    fn fabric_folder(ranges: &[&str], log: &str) -> (String, Loader) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("mods")).unwrap();
        for (i, range) in ranges.iter().enumerate() {
            let json = format!(
                r#"{{"schemaVersion":1,"id":"m{i}","version":"1.0.{i}","depends":{{"minecraft":"{range}"}}}}"#
            );
            let jar = make_jar(&[("fabric.mod.json", &json)]);
            std::fs::write(tmp.path().join(format!("mods/m{i}.jar")), jar).unwrap();
        }
        if !log.is_empty() {
            std::fs::create_dir_all(tmp.path().join("logs")).unwrap();
            std::fs::write(tmp.path().join("logs/latest.log"), log).unwrap();
        }
        let p = read(tmp.path()).unwrap();
        (p.minecraft, p.loader)
    }

    #[test]
    fn guesses_year_versions() {
        // An old mod with a wide range must not pull the pack back to 1.20.2.
        let mods = [">=26.3 <26.4", "26.3", "~26.3", ">=26.2", ">=1.20.2"];
        assert_eq!(fabric_folder(&mods, ""), ("26.3".into(), Loader::Fabric));
        let next = ["~27.1", ">=27.1", ">=26.3", "27.1.x", ">=1.21"];
        assert_eq!(fabric_folder(&next, "").0, "27.1");
        assert_eq!(fabric_folder(&["~30.2.1", ">=30.2"], "").0, "30.2.1");
        for v in ["1.7.10", "1.21", "26.1", "26.1.2", "27.4", "99.1"] {
            assert!(is_mc_version(v), "{v}");
        }
        for v in [
            "26", "2.0", "25.4", "0.20.1", "1.", "1.20.1.4", "2026.1", "",
        ] {
            assert!(!is_mc_version(v), "{v}");
        }
    }

    #[test]
    fn the_game_log_settles_it_when_it_fits() {
        let log = |v: &str, l: &str| {
            format!("[23:15:39] [main/INFO]: Loading Minecraft {v} with {l} Loader 0.20.1\n")
        };
        // Every mod also runs on 27.1.2, and that is what was played.
        let mods = [">=27.1", "~27.1"];
        assert_eq!(
            fabric_folder(&mods, &log("27.1.2", "Quilt")),
            ("27.1.2".into(), Loader::Quilt)
        );
        // A log from before the pack moved on does not count.
        assert_eq!(
            fabric_folder(&["~26.3", "26.3"], &log("1.21.1", "Fabric")).0,
            "26.3"
        );
    }

    #[test]
    fn write_and_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = Pack::new(Format::Folder);
        let mut a = Entry::new("mods/a.jar");
        a.bytes = Some(b"a".to_vec());
        let mut client = Entry::new("mods/client.jar");
        client.bytes = Some(b"c".to_vec());
        client.env.server = SideSupport::Unsupported;
        p.entries = vec![a, client];
        let out = tmp.path().join("server");
        let fetch = |_: &Entry| -> Result<Vec<u8>> { anyhow::bail!("no") };
        write(&p, &out, Some(OverrideSide::Server), &fetch).unwrap();
        assert!(out.join("mods/a.jar").is_file());
        assert!(!out.join("mods/client.jar").exists());

        let mut read_back = read(&out).unwrap();
        read_back.origin = Some(out.clone());
        read_back.entries.clear();
        let mut b = Entry::new("mods/b.jar");
        b.bytes = Some(b"b".to_vec());
        read_back.entries.push(b);
        sync_in_place(&read_back, &fetch).unwrap();
        assert!(!out.join("mods/a.jar").exists());
        assert!(out.join("mods/b.jar").is_file());
    }
}
