//! Modrinth API v2 client. No key needed.

use crate::net::{DAY, HOUR, Net};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FileHashes {
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VersionFile {
    pub hashes: FileHashes,
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Dependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub file_name: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub version_type: String,
    pub date_published: String,
    pub files: Vec<VersionFile>,
    pub dependencies: Vec<Dependency>,
}

impl Version {
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    pub fn file_by_sha1(&self, sha1: &str) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.hashes.sha1.eq_ignore_ascii_case(sha1))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub client_side: String,
    pub server_side: String,
    pub project_type: String,
    pub downloads: u64,
    pub categories: Vec<String>,
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
    pub license: Value,
    pub icon_url: Option<String>,
}

impl Project {
    pub fn page(&self) -> String {
        let kind = if self.project_type.is_empty() {
            "mod"
        } else {
            &self.project_type
        };
        format!("https://modrinth.com/{kind}/{}", self.slug)
    }

    pub fn is_library(&self) -> bool {
        self.categories.iter().any(|c| c == "library")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Hit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub downloads: u64,
    pub project_type: String,
    pub author: String,
    pub categories: Vec<String>,
    pub versions: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    pub icon_url: Option<String>,
}

impl Hit {
    pub fn page(&self) -> String {
        format!("https://modrinth.com/{}/{}", self.project_type, self.slug)
    }
}

pub struct Modrinth<'a> {
    pub net: &'a Net,
}

const NONE: &str = "__none__";

impl<'a> Modrinth<'a> {
    pub fn new(net: &'a Net) -> Self {
        Modrinth { net }
    }

    /// sha1 -> version. Batched, and each answer is cached per hash.
    pub fn versions_by_sha1(&self, hashes: &[String]) -> Result<HashMap<String, Version>> {
        let mut out = HashMap::new();
        let mut todo = Vec::new();
        for h in hashes {
            let h = h.to_ascii_lowercase();
            match self.net.cached(&format!("mr-hash-{h}"), 3 * DAY) {
                Some(Value::String(s)) if s == NONE => {}
                Some(v) => {
                    if let Ok(ver) = serde_json::from_value::<Version>(v) {
                        out.insert(h, ver);
                    }
                }
                None => todo.push(h),
            }
        }
        todo.sort();
        todo.dedup();
        if todo.is_empty() || self.net.offline {
            return Ok(out);
        }
        for chunk in todo.chunks(400) {
            let body = json!({ "hashes": chunk, "algorithm": "sha1" });
            let v = self
                .net
                .post_json(&format!("{API}/version_files"), &body, &[], HOUR)?;
            let map: HashMap<String, Version> = serde_json::from_value(v).unwrap_or_default();
            for h in chunk {
                match map.get(h) {
                    Some(ver) => {
                        self.net.store(
                            &format!("mr-hash-{h}"),
                            &serde_json::to_value(ver).unwrap_or(Value::Null),
                        );
                        out.insert(h.clone(), ver.clone());
                    }
                    None => self.net.store(&format!("mr-hash-{h}"), &json!(NONE)),
                }
            }
        }
        Ok(out)
    }

    /// sha1 -> newest version for the given loaders/game versions.
    pub fn latest_by_sha1(
        &self,
        hashes: &[String],
        loaders: &[&str],
        game_versions: &[&str],
    ) -> Result<HashMap<String, Version>> {
        let mut out = HashMap::new();
        for chunk in hashes.chunks(400) {
            let mut body = json!({ "hashes": chunk, "algorithm": "sha1" });
            if !loaders.is_empty() {
                body["loaders"] = json!(loaders);
            }
            if !game_versions.is_empty() {
                body["game_versions"] = json!(game_versions);
            }
            let v = self
                .net
                .post_json(&format!("{API}/version_files/update"), &body, &[], HOUR)?;
            let map: HashMap<String, Version> = serde_json::from_value(v).unwrap_or_default();
            out.extend(map);
        }
        Ok(out)
    }

    pub fn projects(&self, ids: &[String]) -> Result<HashMap<String, Project>> {
        let mut out = HashMap::new();
        let mut todo = Vec::new();
        for id in ids {
            match self.net.cached(&format!("mr-project2-{id}"), DAY) {
                Some(v) => {
                    if let Ok(p) = serde_json::from_value::<Project>(v) {
                        out.insert(id.clone(), p);
                    }
                }
                None => todo.push(id.clone()),
            }
        }
        todo.sort();
        todo.dedup();
        if todo.is_empty() || self.net.offline {
            return Ok(out);
        }
        for chunk in todo.chunks(100) {
            let ids_json = serde_json::to_string(chunk)?;
            let v =
                self.net
                    .get_json(&format!("{API}/projects"), &[("ids", ids_json)], &[], HOUR)?;
            let list: Vec<Project> = serde_json::from_value(v).unwrap_or_default();
            for p in list {
                self.net.store(
                    &format!("mr-project2-{}", p.id),
                    &serde_json::to_value(&p).unwrap_or(Value::Null),
                );
                out.insert(p.id.clone(), p);
            }
        }
        Ok(out)
    }

    /// Project by id or slug. `Ok(None)` when it doesn't exist.
    pub fn project(&self, id_or_slug: &str) -> Result<Option<Project>> {
        // Names and text from logs end up here too; those can't be a slug.
        let ok = |c: char| c.is_ascii_alphanumeric() || "-_.+!".contains(c);
        if id_or_slug.is_empty() || id_or_slug.starts_with('.') || !id_or_slug.chars().all(ok) {
            return Ok(None);
        }
        match self
            .net
            .get_json(&format!("{API}/project/{id_or_slug}"), &[], &[], DAY)
        {
            Ok(v) => Ok(serde_json::from_value(v).ok()),
            Err(e) if crate::net::is_not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn project_versions(
        &self,
        id: &str,
        loaders: &[&str],
        game_versions: &[&str],
    ) -> Result<Vec<Version>> {
        let mut q = Vec::new();
        if !loaders.is_empty() {
            q.push(("loaders", serde_json::to_string(loaders)?));
        }
        if !game_versions.is_empty() {
            q.push(("game_versions", serde_json::to_string(game_versions)?));
        }
        match self
            .net
            .get_json(&format!("{API}/project/{id}/version"), &q, &[], HOUR)
        {
            Ok(v) => Ok(serde_json::from_value(v).unwrap_or_default()),
            Err(e) if crate::net::is_not_found(&e) => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    /// Minecraft release versions, newest first.
    pub fn game_versions(&self) -> Result<Vec<String>> {
        let v = self
            .net
            .get_json(&format!("{API}/tag/game_version"), &[], &[], DAY)?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter(|x| x["version_type"].as_str() == Some("release"))
                    .filter_map(|x| x["version"].as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Search. `facets` is a list of OR-groups that are ANDed together.
    pub fn search(
        &self,
        query: &str,
        facets: &[Vec<String>],
        index: &str,
        limit: usize,
    ) -> Result<Vec<Hit>> {
        let mut q = vec![
            ("query", query.to_string()),
            ("index", index.to_string()),
            ("limit", limit.clamp(1, 100).to_string()),
        ];
        if !facets.is_empty() {
            q.push(("facets", serde_json::to_string(facets)?));
        }
        let v = self
            .net
            .get_json(&format!("{API}/search"), &q, &[], 6 * HOUR)?;
        Ok(serde_json::from_value(v["hits"].clone()).unwrap_or_default())
    }
}

/// Facets for a loader + MC version + project type search.
pub fn facets(project_type: &str, loaders: &[&str], mc: Option<&str>) -> Vec<Vec<String>> {
    let mut f = vec![vec![format!("project_type:{project_type}")]];
    if !loaders.is_empty() {
        f.push(loaders.iter().map(|l| format!("categories:{l}")).collect());
    }
    if let Some(mc) = mc.filter(|m| !m.is_empty()) {
        f.push(vec![format!("versions:{mc}")]);
    }
    f
}

/// Hosts a published .mrpack may download from.
pub fn allowed_host(url: &str) -> bool {
    let h = crate::net::host(url).to_ascii_lowercase();
    matches!(
        h.as_str(),
        "cdn.modrinth.com" | "github.com" | "raw.githubusercontent.com" | "gitlab.com"
    )
}
