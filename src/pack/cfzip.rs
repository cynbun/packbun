//! CurseForge modpack zip: manifest.json, overrides/, optional modlist.html.

use super::{Fetch, ZipOut, read_overrides};
use crate::curseforge::CurseForge;
use crate::model::{CurseForgeRef, Entry, Format, Kind, Loader, OverrideSide, Pack};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::io::{Read, Seek};

pub fn read<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Pack> {
    let text = {
        let mut f = zip.by_name("manifest.json")?;
        let mut s = String::new();
        f.read_to_string(&mut s)
            .context("manifest.json isn't valid UTF-8")?;
        s
    };
    let mut pack = parse_manifest(text.trim_start_matches('\u{feff}'))?;
    let dir = pack
        .extra
        .get("overrides")
        .and_then(|v| v.as_str())
        .unwrap_or("overrides")
        .to_string();
    read_overrides(zip, &mut pack, &dir, OverrideSide::Both)?;
    Ok(pack)
}

pub fn parse_manifest(text: &str) -> Result<Pack> {
    let v: Value = serde_json::from_str(text).context("manifest.json is not valid JSON")?;
    let mut pack = Pack::new(Format::CurseForge);
    pack.name = v["name"].as_str().unwrap_or("").to_string();
    pack.version = v["version"].as_str().unwrap_or("").to_string();
    pack.author = v["author"].as_str().unwrap_or("").to_string();
    pack.minecraft = v["minecraft"]["version"].as_str().unwrap_or("").to_string();
    let loaders = v["minecraft"]["modLoaders"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let primary = loaders
        .iter()
        .find(|l| l["primary"].as_bool().unwrap_or(false))
        .or(loaders.first());
    if let Some(id) = primary.and_then(|l| l["id"].as_str()) {
        let (name, ver) = id.split_once('-').unwrap_or((id, ""));
        if let Some(l) = Loader::parse(name) {
            pack.loader = l;
            pack.loader_version = ver.to_string();
        }
    }
    for f in v["files"].as_array().into_iter().flatten() {
        let (Some(project), Some(file)) = (f["projectID"].as_u64(), f["fileID"].as_u64()) else {
            continue;
        };
        let mut e = Entry::new(format!("mods/curseforge-{project}-{file}.jar"));
        e.name = format!("CurseForge project {project}");
        e.unresolved = true;
        e.optional = !f["required"].as_bool().unwrap_or(true);
        e.source.curseforge = Some(CurseForgeRef {
            project_id: project,
            file_id: file,
        });
        pack.entries.push(e);
    }
    if let Some(o) = v["overrides"].as_str() {
        pack.extra.insert("overrides".into(), json!(o));
    }
    Ok(pack)
}

/// Fills in file names, kinds, hashes and download urls for manifest entries.
/// Returns notes about files that couldn't be resolved.
pub fn resolve(pack: &mut Pack, cf: &CurseForge) -> Result<Vec<String>> {
    let ids: Vec<u64> = pack
        .entries
        .iter()
        .filter(|e| e.unresolved)
        .filter_map(|e| e.source.curseforge.as_ref().map(|r| r.file_id))
        .collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let files = cf.files(&ids)?;
    let mod_ids: Vec<u64> = files.values().map(|f| f.mod_id).collect();
    let mods = cf.mods(&mod_ids).unwrap_or_default();
    let mut notes = Vec::new();
    for e in pack.entries.iter_mut().filter(|e| e.unresolved) {
        let Some(r) = e.source.curseforge.clone() else {
            continue;
        };
        let Some(f) = files.get(&r.file_id) else {
            notes.push(format!(
                "CurseForge file {} (project {}) wasn't found; it may have been deleted",
                r.file_id, r.project_id
            ));
            continue;
        };
        let m = mods.get(&r.project_id);
        let kind = m
            .and_then(|m| m.class_id)
            .map(Kind::from_curseforge_class)
            .unwrap_or(Kind::Mod);
        let folder = kind.folder();
        let folder = if folder.is_empty() { "mods" } else { folder };
        e.path = format!("{folder}/{}", crate::pack::safe_file_name(&f.file_name));
        e.kind = kind;
        e.name = m
            .map(|m| m.name.clone())
            .unwrap_or_else(|| f.display_name.clone());
        e.hashes.sha1 = f.sha1();
        e.hashes.murmur2 = Some(f.file_fingerprint as u32);
        e.size = Some(f.file_length);
        if let Some(u) = &f.download_url {
            e.source.urls = vec![u.clone()];
        }
        e.page = m
            .map(|m| m.links.website_url.clone())
            .filter(|u| !u.is_empty());
        e.unresolved = false;
    }
    Ok(notes)
}

pub fn build_manifest(pack: &Pack, files: &[&Entry]) -> Value {
    let mut loaders = vec![];
    if let Some(prefix) = pack.loader.curseforge_prefix() {
        loaders.push(json!({ "id": format!("{prefix}-{}", pack.loader_version), "primary": true }));
    }
    let files: Vec<Value> = files
        .iter()
        .filter_map(|e| {
            e.source.curseforge.as_ref().map(|r| {
                json!({ "projectID": r.project_id, "fileID": r.file_id, "required": !e.optional })
            })
        })
        .collect();
    json!({
        "minecraft": { "version": pack.minecraft, "modLoaders": loaders },
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "name": pack.name,
        "version": pack.version,
        "author": pack.author,
        "files": files,
        "overrides": "overrides",
    })
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn write(pack: &Pack, fetch: Fetch) -> Result<(Vec<u8>, Vec<String>)> {
    let mut notes = Vec::new();
    let mut zip = ZipOut::new();
    let mut listed = Vec::new();
    // CurseForge zips have one overrides folder and no server side, so
    // server-only files are left out and a client copy wins over a shared one.
    let mut files: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let mut server_only = 0;
    for o in pack
        .overrides
        .iter()
        .filter(|o| o.side == OverrideSide::Both)
    {
        files.insert(o.path.clone(), o.bytes.clone());
    }
    for o in &pack.overrides {
        match o.side {
            OverrideSide::Client => {
                files.insert(o.path.clone(), o.bytes.clone());
            }
            OverrideSide::Server => server_only += 1,
            OverrideSide::Both => {}
        }
    }
    for e in &pack.entries {
        if e.env.server_only() {
            server_only += 1;
            continue;
        }
        if e.source.curseforge.is_some() && !e.is_disabled() {
            listed.push(e);
        } else {
            let bytes = match e.bytes.as_ref() {
                Some(b) => b.clone(),
                None => {
                    fetch(e).with_context(|| format!("getting {} to put in overrides", e.path))?
                }
            };
            files.insert(e.path.clone(), bytes);
        }
    }
    for (path, bytes) in &files {
        zip.add(&format!("overrides/{path}"), bytes)?;
    }
    if server_only > 0 {
        notes.push(format!(
            "{server_only} server-only file(s) left out; CurseForge client packs have no server side"
        ));
    }
    let manifest = build_manifest(pack, &listed);
    zip.add(
        "manifest.json",
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;
    let mut html = String::from("<ul>\n");
    for e in &listed {
        let link = e.page.clone().unwrap_or_else(|| {
            format!(
                "https://www.curseforge.com/projects/{}",
                e.source
                    .curseforge
                    .as_ref()
                    .map(|r| r.project_id)
                    .unwrap_or(0)
            )
        });
        html.push_str(&format!(
            "<li><a href=\"{}\">{}</a></li>\n",
            html_escape(&link),
            html_escape(&e.name)
        ));
    }
    html.push_str("</ul>\n");
    zip.add("modlist.html", html.as_bytes())?;
    Ok((zip.finish()?, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OverrideFile;
    use anyhow::bail;

    fn no_fetch(e: &Entry) -> Result<Vec<u8>> {
        bail!("no fetch in tests: {}", e.path)
    }

    #[test]
    fn round_trip() {
        let mut p = Pack::new(Format::CurseForge);
        p.name = "CF Pack".into();
        p.version = "2.0".into();
        p.author = "someone".into();
        p.minecraft = "1.20.1".into();
        p.loader = Loader::Forge;
        p.loader_version = "47.2.0".into();
        let mut e = Entry::new("mods/jei.jar");
        e.name = "JEI".into();
        e.source.curseforge = Some(CurseForgeRef {
            project_id: 238222,
            file_id: 5101366,
        });
        p.entries.push(e);
        let mut opt = Entry::new("mods/optional.jar");
        opt.optional = true;
        opt.source.curseforge = Some(CurseForgeRef {
            project_id: 1,
            file_id: 2,
        });
        p.entries.push(opt);
        let mut local = Entry::new("mods/own.jar");
        local.bytes = Some(b"own".to_vec());
        p.entries.push(local);
        p.overrides.push(OverrideFile {
            path: "config/a.cfg".into(),
            side: OverrideSide::Both,
            bytes: b"x".to_vec(),
        });
        let (bytes, _) = write(&p, &no_fetch).unwrap();
        let back = crate::pack::read_bytes(&bytes).unwrap();
        assert_eq!(back.format, Format::CurseForge);
        assert_eq!(back.loader, Loader::Forge);
        assert_eq!(back.loader_version, "47.2.0");
        assert_eq!(back.minecraft, "1.20.1");
        assert_eq!(back.author, "someone");
        let cf: Vec<_> = back.entries.iter().filter(|e| e.unresolved).collect();
        assert_eq!(cf.len(), 2);
        assert!(cf.iter().any(|e| e.optional));
        assert!(
            back.entries
                .iter()
                .any(|e| e.path == "mods/own.jar" && e.bytes.is_some())
        );
        assert_eq!(back.overrides.len(), 1);
    }

    #[test]
    fn neoforge_loader_id() {
        let p = parse_manifest(
            r#"{"minecraft":{"version":"1.21.1","modLoaders":[{"id":"neoforge-21.1.77","primary":true}]},
               "manifestType":"minecraftModpack","manifestVersion":1,"name":"n","files":[]}"#,
        )
        .unwrap();
        assert_eq!(p.loader, Loader::NeoForge);
        assert_eq!(p.loader_version, "21.1.77");
    }
}

#[cfg(test)]
mod dedupe_tests {
    use super::*;
    use crate::model::OverrideFile;

    #[test]
    fn same_path_in_two_override_folders() {
        let mut p = Pack::new(Format::Modrinth);
        p.minecraft = "1.21.1".into();
        for (side, body) in [
            (OverrideSide::Both, "shared"),
            (OverrideSide::Client, "client"),
            (OverrideSide::Server, "server"),
        ] {
            p.overrides.push(OverrideFile {
                path: "config/a.toml".into(),
                side,
                bytes: body.as_bytes().to_vec(),
            });
        }
        let fetch = |_: &Entry| -> Result<Vec<u8>> { anyhow::bail!("no") };
        let (bytes, notes) = write(&p, &fetch).unwrap();
        let back = crate::pack::read_bytes(&bytes).unwrap();
        assert_eq!(back.overrides.len(), 1);
        assert_eq!(back.overrides[0].bytes, b"client");
        assert!(notes.iter().any(|n| n.contains("server-only")));
    }
}
