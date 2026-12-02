//! The built-in rule list (src/rules.toml), compiled into the binary.

use crate::report::Severity;
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::OnceLock;

const RULES: &str = include_str!("rules.toml");

#[derive(Debug, Deserialize)]
pub struct Conflict {
    pub a: Vec<String>,
    pub b: Vec<String>,
    pub severity: Severity,
    pub title: String,
    pub hint: String,
}

#[derive(Debug, Deserialize)]
pub struct Exclusive {
    pub mods: Vec<String>,
    pub severity: Severity,
    pub title: String,
    pub hint: String,
}

#[derive(Debug, Deserialize)]
pub struct Obsolete {
    pub id: String,
    pub since: String,
    pub severity: Severity,
    pub why: String,
}

#[derive(Debug, Deserialize)]
pub struct Perf {
    pub name: String,
    pub what: String,
    pub slugs: Vec<String>,
    pub present: Vec<String>,
    pub side: String,
}

#[derive(Debug, Deserialize)]
pub struct Suggest {
    pub when: Vec<String>,
    #[serde(default)]
    pub unless: Vec<String>,
    pub slug: String,
    pub why: String,
}

#[derive(Debug, Deserialize)]
pub struct Client {
    pub only: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Rules {
    #[serde(default)]
    pub conflict: Vec<Conflict>,
    #[serde(default)]
    pub exclusive: Vec<Exclusive>,
    #[serde(default)]
    pub obsolete: Vec<Obsolete>,
    #[serde(default)]
    pub perf: Vec<Perf>,
    #[serde(default)]
    pub suggest: Vec<Suggest>,
    pub client: Client,
}

pub fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| match toml::from_str(RULES) {
        Ok(r) => r,
        Err(e) => panic!("src/rules.toml is broken: {e}"),
    })
}

/// Lowercase, `-` and spaces to `_`, so `dynamic-fps` matches `dynamic_fps`.
pub fn norm(id: &str) -> String {
    id.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

/// The set of ids present in a pack, normalized.
#[derive(Debug, Default, Clone)]
pub struct Present {
    ids: HashSet<String>,
}

impl Present {
    pub fn insert(&mut self, id: &str) {
        if !id.is_empty() {
            self.ids.insert(norm(id));
        }
    }
    pub fn has(&self, id: &str) -> bool {
        self.ids.contains(&norm(id))
    }
    pub fn any(&self, ids: &[String]) -> Vec<String> {
        ids.iter().filter(|i| self.has(i)).cloned().collect()
    }
}

pub fn is_client_only(ids: &[String]) -> bool {
    let r = rules();
    ids.iter()
        .any(|i| r.client.only.iter().any(|c| norm(c) == norm(i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_parse() {
        let r = rules();
        assert!(r.conflict.len() >= 5);
        assert!(r.exclusive.iter().any(|e| e.title.contains("minimap")));
        assert!(r.perf.iter().any(|p| p.name == "Sodium"));
        assert!(!r.client.only.is_empty());
    }

    #[test]
    fn ids_normalize() {
        let mut p = Present::default();
        p.insert("Dynamic-FPS");
        assert!(p.has("dynamic_fps"));
        assert!(is_client_only(&["Sodium".into()]));
    }
}
