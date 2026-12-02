//! CurseForge API client. Needs `CURSEFORGE_API_KEY`; everything that calls
//! it checks `available()` first and says what it skips when there's no key.

use crate::net::{DAY, HOUR, Net};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const API: &str = "https://api.curseforge.com";
pub const MINECRAFT: u32 = 432;
pub const CLASS_MODPACK: u32 = 4471;

pub const NO_KEY: &str = "CURSEFORGE_API_KEY is not set, so CurseForge lookups are skipped. \
     See the README for how to get a key.";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct FileHash {
    pub value: String,
    pub algo: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct FileDependency {
    pub mod_id: u64,
    pub relation_type: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct File {
    pub id: u64,
    pub mod_id: u64,
    pub display_name: String,
    pub file_name: String,
    pub release_type: u32,
    pub hashes: Vec<FileHash>,
    pub file_length: u64,
    pub download_url: Option<String>,
    pub game_versions: Vec<String>,
    pub dependencies: Vec<FileDependency>,
    pub file_fingerprint: u64,
    pub file_date: String,
}

impl File {
    pub fn sha1(&self) -> Option<String> {
        self.hashes
            .iter()
            .find(|h| h.algo == 1)
            .map(|h| h.value.to_ascii_lowercase())
    }

    pub fn supports_loader(&self, loader: crate::model::Loader) -> bool {
        let want = loader.to_string();
        let names: Vec<&String> = self
            .game_versions
            .iter()
            .filter(|g| {
                matches!(
                    g.to_ascii_lowercase().as_str(),
                    "forge" | "fabric" | "quilt" | "neoforge"
                )
            })
            .collect();
        // Resource packs and shaders list no loader at all.
        names.is_empty()
            || names.iter().any(|n| {
                n.eq_ignore_ascii_case(&want)
                    || loader
                        .accepts()
                        .iter()
                        .any(|a| n.eq_ignore_ascii_case(&a.to_string()))
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Logo {
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Links {
    pub website_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Author {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct FileIndex {
    pub game_version: String,
    pub file_id: u64,
    pub filename: String,
    pub release_type: u32,
    pub mod_loader: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Mod {
    pub id: u64,
    pub name: String,
    pub slug: String,
    pub summary: String,
    pub links: Links,
    pub class_id: Option<u32>,
    pub download_count: f64,
    pub authors: Vec<Author>,
    pub latest_files_indexes: Vec<FileIndex>,
    pub allow_mod_distribution: Option<bool>,
    pub logo: Option<Logo>,
}

impl Mod {
    pub fn icon(&self) -> Option<String> {
        self.logo
            .as_ref()
            .map(|l| l.thumbnail_url.clone())
            .filter(|u| !u.is_empty())
    }
}

pub struct CurseForge<'a> {
    net: &'a Net,
}

impl<'a> CurseForge<'a> {
    pub fn new(net: &'a Net) -> Self {
        CurseForge { net }
    }

    pub fn available(&self) -> bool {
        self.net.cf_key().is_some()
    }

    fn key(&self) -> Result<&str> {
        match self.net.cf_key() {
            Some(k) => Ok(k),
            None => bail!("{NO_KEY}"),
        }
    }

    fn post(&self, path: &str, body: Value, ttl: u64) -> Result<Value> {
        let key = self.key()?;
        self.net
            .post_json(&format!("{API}{path}"), &body, &[("x-api-key", key)], ttl)
    }

    fn get(&self, path: &str, q: &[(&str, String)], ttl: u64) -> Result<Value> {
        let key = self.key()?;
        self.net
            .get_json(&format!("{API}{path}"), q, &[("x-api-key", key)], ttl)
    }

    /// Fingerprint -> (mod id, file).
    pub fn fingerprints(&self, fps: &[u32]) -> Result<HashMap<u32, File>> {
        let mut out = HashMap::new();
        let mut fps = fps.to_vec();
        fps.sort();
        fps.dedup();
        for chunk in fps.chunks(500) {
            let v = self.post(
                &format!("/v1/fingerprints/{MINECRAFT}"),
                json!({ "fingerprints": chunk }),
                3 * DAY,
            )?;
            for m in v["data"]["exactMatches"].as_array().into_iter().flatten() {
                if let Ok(f) = serde_json::from_value::<File>(m["file"].clone()) {
                    out.insert(f.file_fingerprint as u32, f);
                }
            }
        }
        Ok(out)
    }

    pub fn files(&self, ids: &[u64]) -> Result<HashMap<u64, File>> {
        let mut out = HashMap::new();
        for chunk in ids.chunks(500) {
            let v = self.post("/v1/mods/files", json!({ "fileIds": chunk }), 3 * DAY)?;
            let list: Vec<File> = serde_json::from_value(v["data"].clone()).unwrap_or_default();
            for f in list {
                out.insert(f.id, f);
            }
        }
        Ok(out)
    }

    pub fn mods(&self, ids: &[u64]) -> Result<HashMap<u64, Mod>> {
        let mut out = HashMap::new();
        let mut ids = ids.to_vec();
        ids.sort();
        ids.dedup();
        for chunk in ids.chunks(500) {
            let v = self.post(
                "/v1/mods",
                json!({ "modIds": chunk, "filterPcOnly": true }),
                DAY,
            )?;
            let list: Vec<Mod> = serde_json::from_value(v["data"].clone()).unwrap_or_default();
            for m in list {
                out.insert(m.id, m);
            }
        }
        Ok(out)
    }

    pub fn search(
        &self,
        query: &str,
        class_id: u32,
        mc: Option<&str>,
        loader: Option<crate::model::Loader>,
        limit: usize,
    ) -> Result<Vec<Mod>> {
        let mut q = vec![
            ("gameId", MINECRAFT.to_string()),
            ("classId", class_id.to_string()),
            ("searchFilter", query.to_string()),
            ("sortField", "2".to_string()),
            ("sortOrder", "desc".to_string()),
            ("pageSize", limit.clamp(1, 50).to_string()),
        ];
        if let Some(mc) = mc.filter(|m| !m.is_empty()) {
            q.push(("gameVersion", mc.to_string()));
        }
        // Quilt runs Fabric mods, and most are only tagged Fabric on CurseForge.
        if let Some(l) =
            loader.filter(|l| l.curseforge_type() != 0 && *l != crate::model::Loader::Quilt)
        {
            q.push(("modLoaderType", l.curseforge_type().to_string()));
        }
        let v = self.get("/v1/mods/search", &q, 6 * HOUR)?;
        Ok(serde_json::from_value(v["data"].clone()).unwrap_or_default())
    }

    /// Exact slug lookup, any project type.
    pub fn by_slug(&self, slug: &str) -> Result<Option<Mod>> {
        let q = vec![
            ("gameId", MINECRAFT.to_string()),
            ("slug", slug.to_string()),
        ];
        let v = self.get("/v1/mods/search", &q, DAY)?;
        let list: Vec<Mod> = serde_json::from_value(v["data"].clone()).unwrap_or_default();
        Ok(list.into_iter().find(|m| m.slug.eq_ignore_ascii_case(slug)))
    }

    pub fn mod_files(
        &self,
        mod_id: u64,
        mc: Option<&str>,
        loader: Option<crate::model::Loader>,
    ) -> Result<Vec<File>> {
        let mut q = vec![("pageSize", "50".to_string())];
        if let Some(mc) = mc.filter(|m| !m.is_empty()) {
            q.push(("gameVersion", mc.to_string()));
        }
        // Quilt runs Fabric mods, and most are only tagged Fabric on CurseForge.
        if let Some(l) =
            loader.filter(|l| l.curseforge_type() != 0 && *l != crate::model::Loader::Quilt)
        {
            q.push(("modLoaderType", l.curseforge_type().to_string()));
        }
        let v = self.get(&format!("/v1/mods/{mod_id}/files"), &q, HOUR)?;
        Ok(serde_json::from_value(v["data"].clone()).unwrap_or_default())
    }
}

pub fn is_cf_host(url: &str) -> bool {
    let h = crate::net::host(url).to_ascii_lowercase();
    h.ends_with("forgecdn.net") || h.ends_with("curseforge.com")
}

pub fn release_label(t: u32) -> &'static str {
    match t {
        1 => "release",
        2 => "beta",
        3 => "alpha",
        _ => "unknown",
    }
}
