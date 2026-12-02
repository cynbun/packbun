//! Modrinth .mrpack: modrinth.index.json plus overrides folders.

use super::{Fetch, ZipOut, override_dir_for, read_overrides, safe_path, side_dir};
use crate::model::{Entry, Env, Format, Loader, ModrinthRef, OverrideSide, Pack, SideSupport};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::io::{Read, Seek};

pub fn read<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<Pack> {
    let text = {
        let mut f = zip.by_name("modrinth.index.json")?;
        let mut s = String::new();
        f.read_to_string(&mut s)
            .context("modrinth.index.json isn't valid UTF-8")?;
        s
    };
    let mut pack = parse_index(text.trim_start_matches('\u{feff}'))?;
    read_overrides(zip, &mut pack, "overrides", OverrideSide::Both)?;
    read_overrides(zip, &mut pack, "client-overrides", OverrideSide::Client)?;
    read_overrides(zip, &mut pack, "server-overrides", OverrideSide::Server)?;
    Ok(pack)
}

pub fn parse_index(text: &str) -> Result<Pack> {
    let v: Value = serde_json::from_str(text).context("modrinth.index.json is not valid JSON")?;
    if v["game"].as_str().is_some_and(|g| g != "minecraft") {
        bail!("this .mrpack is for {}, not Minecraft", v["game"]);
    }
    let mut pack = Pack::new(Format::Modrinth);
    pack.name = v["name"].as_str().unwrap_or("").to_string();
    pack.version = v["versionId"].as_str().unwrap_or("").to_string();
    pack.summary = v["summary"].as_str().unwrap_or("").to_string();
    let deps = v["dependencies"].as_object().cloned().unwrap_or_default();
    pack.minecraft = deps
        .get("minecraft")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    for (key, loader) in [
        ("neoforge", Loader::NeoForge),
        ("forge", Loader::Forge),
        ("quilt-loader", Loader::Quilt),
        ("fabric-loader", Loader::Fabric),
    ] {
        if let Some(ver) = deps.get(key).and_then(|x| x.as_str()) {
            pack.loader = loader;
            pack.loader_version = ver.to_string();
            break;
        }
    }
    for f in v["files"].as_array().into_iter().flatten() {
        let raw = f["path"].as_str().unwrap_or("");
        let Some(path) = safe_path(raw) else {
            eprintln!("warning: skipping file with unsafe path in index: {raw}");
            continue;
        };
        let mut e = Entry::new(path);
        e.hashes.sha1 = f["hashes"]["sha1"].as_str().map(|s| s.to_ascii_lowercase());
        e.hashes.sha512 = f["hashes"]["sha512"]
            .as_str()
            .map(|s| s.to_ascii_lowercase());
        e.size = f["fileSize"].as_u64();
        e.source.urls = f["downloads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| u.as_str().map(String::from))
            .collect();
        if let Some(env) = f["env"].as_object() {
            e.env = Env {
                client: SideSupport::parse(
                    env.get("client")
                        .and_then(|x| x.as_str())
                        .unwrap_or("required"),
                ),
                server: SideSupport::parse(
                    env.get("server")
                        .and_then(|x| x.as_str())
                        .unwrap_or("required"),
                ),
            };
            e.optional = e.env.client == SideSupport::Optional;
        }
        // Modrinth CDN urls carry the project and version ids.
        if let Some(r) = e.source.urls.iter().find_map(|u| modrinth_ref_from_url(u)) {
            e.source.modrinth = Some(r);
        }
        pack.entries.push(e);
    }
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            if !matches!(
                k.as_str(),
                "formatVersion"
                    | "game"
                    | "versionId"
                    | "name"
                    | "summary"
                    | "files"
                    | "dependencies"
            ) {
                pack.extra.insert(k.clone(), val.clone());
            }
        }
    }
    Ok(pack)
}

/// `https://cdn.modrinth.com/data/<project>/versions/<version>/<file>`
pub fn modrinth_ref_from_url(url: &str) -> Option<ModrinthRef> {
    let rest = url.strip_prefix("https://cdn.modrinth.com/data/")?;
    let mut it = rest.split('/');
    let project = it.next()?;
    if it.next()? != "versions" {
        return None;
    }
    let version = it.next()?;
    Some(ModrinthRef {
        project_id: project.to_string(),
        version_id: version.to_string(),
    })
}

fn env_json(env: &Env, optional: bool) -> Option<Value> {
    let mut client = env.client;
    let mut server = env.server;
    // `optional` only matters when the env doesn't already say something
    // (it comes from CurseForge `required: false`). An explicit env is kept as is.
    if optional && client == SideSupport::Required && server == SideSupport::Required {
        client = SideSupport::Optional;
        server = SideSupport::Optional;
    }
    let fix = |s: SideSupport| match s {
        SideSupport::Unknown => SideSupport::Required,
        s => s,
    };
    let (client, server) = (fix(client), fix(server));
    if client == SideSupport::Required && server == SideSupport::Required {
        return None;
    }
    Some(json!({ "client": client.as_str(), "server": server.as_str() }))
}

/// Can this entry be listed in the index as a download?
pub fn linkable(e: &Entry) -> bool {
    e.hashes.sha1.is_some()
        && e.hashes.sha512.is_some()
        && e.size.is_some()
        && !e.source.urls.is_empty()
}

pub fn build_index(pack: &Pack, linked: &[&Entry]) -> Value {
    let mut deps = Map::new();
    deps.insert("minecraft".into(), json!(pack.minecraft));
    if let Some(k) = pack.loader.mrpack_key() {
        deps.insert(k.into(), json!(pack.loader_version));
    }
    let files: Vec<Value> = linked
        .iter()
        .map(|e| {
            let mut f = json!({
                "path": e.path,
                "hashes": { "sha1": e.hashes.sha1, "sha512": e.hashes.sha512 },
                "downloads": e.source.urls,
                "fileSize": e.size,
            });
            if let Some(env) = env_json(&e.env, e.optional) {
                f["env"] = env;
            }
            f
        })
        .collect();
    let mut idx = json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": if pack.version.is_empty() { "1.0.0" } else { &pack.version },
        "name": pack.name,
        "files": files,
        "dependencies": deps,
    });
    if !pack.summary.is_empty() {
        idx["summary"] = json!(pack.summary);
    }
    for (k, v) in &pack.extra {
        if let Some(obj) = idx.as_object_mut() {
            obj.entry(k.clone()).or_insert(v.clone());
        }
    }
    idx
}

pub fn write(pack: &Pack, fetch: Fetch) -> Result<(Vec<u8>, Vec<String>)> {
    let mut notes = Vec::new();
    let mut linked = Vec::new();
    let mut zip = ZipOut::new();
    if pack.minecraft.is_empty() {
        notes.push(
            "the Minecraft version is unknown, so the index has an empty one. Pass --mc to set it."
                .into(),
        );
    }
    for e in &pack.entries {
        if linkable(e) {
            let bad: Vec<&String> = e
                .source
                .urls
                .iter()
                .filter(|u| !crate::modrinth::allowed_host(u))
                .collect();
            if !bad.is_empty() {
                notes.push(format!(
                    "{} downloads from {}, which Modrinth won't accept in an uploaded pack (fine for private use)",
                    e.file_name(),
                    crate::net::host(bad[0])
                ));
            }
            linked.push(e);
        } else {
            let bytes = match e.bytes.as_ref() {
                Some(b) => b.clone(),
                None => {
                    fetch(e).with_context(|| format!("getting {} to put in overrides", e.path))?
                }
            };
            zip.add(&format!("{}/{}", override_dir_for(e), e.path), &bytes)?;
        }
    }
    for o in &pack.overrides {
        zip.add(&format!("{}/{}", side_dir(o.side), o.path), &o.bytes)?;
    }
    let idx = build_index(pack, &linked);
    zip.add(
        "modrinth.index.json",
        serde_json::to_string_pretty(&idx)?.as_bytes(),
    )?;
    Ok((zip.finish()?, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OverrideFile;

    fn no_fetch(e: &Entry) -> Result<Vec<u8>> {
        bail!("no fetch in tests: {}", e.path)
    }

    pub fn sample() -> Pack {
        let mut p = Pack::new(Format::Modrinth);
        p.name = "Test Pack".into();
        p.version = "1.2.0".into();
        p.minecraft = "1.21.1".into();
        p.loader = Loader::Fabric;
        p.loader_version = "0.16.9".into();
        let mut e = Entry::new("mods/sodium.jar");
        e.hashes.sha1 = Some("a".repeat(40));
        e.hashes.sha512 = Some("b".repeat(128));
        e.size = Some(1234);
        e.source.urls =
            vec!["https://cdn.modrinth.com/data/AANobbMI/versions/abc/sodium.jar".into()];
        e.env.server = SideSupport::Unsupported;
        p.entries.push(e);
        let mut local = Entry::new("mods/custom.jar");
        local.set_bytes_hashes(b"jar bytes");
        local.bytes = Some(b"jar bytes".to_vec());
        p.entries.push(local);
        p.overrides.push(OverrideFile {
            path: "config/x.toml".into(),
            side: OverrideSide::Both,
            bytes: b"a = 1".to_vec(),
        });
        p.overrides.push(OverrideFile {
            path: "options.txt".into(),
            side: OverrideSide::Client,
            bytes: b"fov:1".to_vec(),
        });
        p
    }

    #[test]
    fn round_trip() {
        let p = sample();
        let (bytes, notes) = write(&p, &no_fetch).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let back = crate::pack::read_bytes(&bytes).unwrap();
        assert_eq!(back.format, Format::Modrinth);
        assert_eq!(back.name, "Test Pack");
        assert_eq!(back.minecraft, "1.21.1");
        assert_eq!(back.loader, Loader::Fabric);
        assert_eq!(back.loader_version, "0.16.9");
        assert_eq!(back.entries.len(), 2);
        let s = back
            .entries
            .iter()
            .find(|e| e.path == "mods/sodium.jar")
            .unwrap();
        assert_eq!(s.env.server, SideSupport::Unsupported);
        assert_eq!(s.source.modrinth.as_ref().unwrap().project_id, "AANobbMI");
        let c = back
            .entries
            .iter()
            .find(|e| e.path == "mods/custom.jar")
            .unwrap();
        assert_eq!(c.bytes.as_deref(), Some(&b"jar bytes"[..]));
        assert_eq!(back.overrides.len(), 2);
        let opt = back
            .overrides
            .iter()
            .find(|o| o.path == "options.txt")
            .unwrap();
        assert_eq!(opt.side, OverrideSide::Client);
    }

    #[test]
    fn rejects_unsafe_paths() {
        let idx = r#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"x",
            "files":[{"path":"../../evil.jar","hashes":{"sha1":"a","sha512":"b"},"downloads":[],"fileSize":1},
                     {"path":"mods/ok.jar","hashes":{"sha1":"a","sha512":"b"},"downloads":[],"fileSize":1}],
            "dependencies":{"minecraft":"1.20.1","forge":"47.2.0"}}"#;
        let p = parse_index(idx).unwrap();
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.loader, Loader::Forge);
    }

    #[test]
    fn warns_about_foreign_hosts() {
        let mut p = sample();
        p.entries[0].source.urls = vec!["https://edge.forgecdn.net/files/1/2/x.jar".into()];
        let (_, notes) = write(&p, &no_fetch).unwrap();
        assert!(notes.iter().any(|n| n.contains("forgecdn")));
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;

    #[test]
    fn explicit_env_survives_a_rewrite() {
        let idx = r#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"x",
            "files":[{"path":"mods/a.jar","hashes":{"sha1":"a","sha512":"b"},"downloads":["https://cdn.modrinth.com/x"],
                      "fileSize":1,"env":{"client":"optional","server":"required"}}],
            "dependencies":{"minecraft":"1.21.1","fabric-loader":"0.16.9"}}"#;
        let p = parse_index(idx).unwrap();
        let linked: Vec<&Entry> = p.entries.iter().collect();
        let out = build_index(&p, &linked);
        assert_eq!(out["files"][0]["env"]["client"], "optional");
        assert_eq!(out["files"][0]["env"]["server"], "required");
    }
}
