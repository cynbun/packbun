//! The window's own settings: theme, recent packs, offline mode. A small
//! TOML file in the OS config folder.

use packbun_core::{brand, net};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    #[serde(default)]
    pub name: String,
    /// "Fabric 0.19.5 on 26.1"
    #[serde(default)]
    pub platform: String,
    /// Set when this is a copy made here: the pack it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub look: Look,
    pub offline: bool,
    pub last_dir: Option<PathBuf>,
    /// Extra places to look for instances.
    pub instance_dirs: Vec<PathBuf>,
    pub recent: Vec<Recent>,
}

pub fn file() -> Option<PathBuf> {
    let dir = match std::env::var_os(brand::CONFIG_ENV) {
        Some(d) => PathBuf::from(d),
        None if net::portable_dir().is_some() => net::portable_dir()?,
        None => directories::ProjectDirs::from("", "", brand::DIR_NAME)?
            .config_dir()
            .to_path_buf(),
    };
    Some(dir.join("window.toml"))
}

impl Store {
    /// A missing file means first start; a broken one is put aside.
    pub fn load() -> Store {
        let Some(f) = file() else {
            return Store::default();
        };
        let Ok(text) = std::fs::read_to_string(&f) else {
            return Store::default();
        };
        toml::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&f, f.with_extension("toml.broken"));
            Store::default()
        })
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let Some(f) = file() else { return Ok(()) };
        net::write_atomic(&f, toml::to_string_pretty(self)?.as_bytes())
    }

    pub fn remember(&mut self, r: Recent) {
        let original = r
            .original
            .clone()
            .or_else(|| self.original_of(&r.path).map(Path::to_path_buf))
            .filter(|o| !crate::files::same_text(o, &r.path));
        self.recent.retain(|x| x.path != r.path);
        self.recent.insert(0, Recent { original, ..r });
        self.recent.truncate(MAX_RECENT);
    }

    /// The pack a working copy was made from.
    pub fn original_of(&self, p: &Path) -> Option<&Path> {
        self.recent
            .iter()
            .find(|r| r.path == p)
            .and_then(|r| r.original.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(p: &str, original: Option<&str>) -> Recent {
        Recent {
            path: p.into(),
            name: p.into(),
            platform: String::new(),
            original: original.map(Into::into),
        }
    }

    #[test]
    fn recents_keep_where_a_copy_came_from() {
        let mut s = Store::default();
        s.remember(r("copy", Some("orig")));
        for n in 0..5 {
            s.remember(r(&format!("p{n}"), None));
        }
        s.remember(r("copy", None));
        assert_eq!(s.recent[0].path, PathBuf::from("copy"));
        assert_eq!(s.original_of(Path::new("copy")), Some(Path::new("orig")));
        assert_eq!(s.recent.len(), 6);
        let back: Store = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
