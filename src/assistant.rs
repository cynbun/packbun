//! What the Crash Assistant mod leaves behind in a game folder:
//! `local/crash_assistant/modlist_history/<time>.json` has one entry per game
//! session with how it ended and every mod in it, including which mixin
//! files belong to which mod.

use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mod {
    pub jar_name: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub mixin_configs: Vec<String>,
    pub jar_jar_mods: Vec<Mod>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    /// Milliseconds since 1970.
    pub timestamp: u64,
    /// For example CLOSED_WITHOUT_CRASH_AFTER_JOIN.
    pub status: String,
    pub mods: Vec<Mod>,
}

impl Session {
    pub fn ended_well(&self) -> bool {
        self.status.contains("WITHOUT_CRASH")
    }
}

/// What differs between two sessions.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// name, old version, new version
    pub updated: Vec<(String, String, String)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.updated.is_empty()
    }
}

/// Sessions, newest first. Empty when the mod isn't used.
pub fn sessions(game: &Path) -> Vec<Session> {
    let dir = game.join("local/crash_assistant/modlist_history");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    // Named after the time, so sorting by name is enough to keep the newest.
    files.sort();
    let mut out: Vec<Session> = files
        .iter()
        .rev()
        .take(30)
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    out.sort_by_key(|s: &Session| std::cmp::Reverse(s.timestamp));
    out
}

/// The session a log belongs to. `started` is when the game session that wrote
/// it began, as far as the logs tell, and `written` when the log was last
/// written, both in seconds since 1970.
pub fn session_for(list: &[Session], started: Option<u64>, written: u64) -> Option<usize> {
    let n = list.iter().position(|s| s.timestamp / 1000 <= written)?;
    let at = list[n].timestamp / 1000;
    let fits = match started {
        // The JVM starts a moment before the first log line.
        Some(t) => at.abs_diff(t) <= 180,
        None => written - at <= 24 * 3600,
    };
    fits.then_some(n)
}

/// What changed between session `n` and the last one before it that ended well.
pub fn since_good(list: &[Session], n: usize) -> Option<(Changes, u64)> {
    let now = list.get(n)?;
    let good = list[n + 1..].iter().find(|s| s.ended_well())?;
    Some((diff(good, now), good.timestamp / 1000))
}

fn diff(old: &Session, new: &Session) -> Changes {
    fn map(s: &Session) -> BTreeMap<&str, &Mod> {
        s.mods
            .iter()
            .map(|m| {
                let id = if m.mod_id.is_empty() {
                    &m.jar_name
                } else {
                    &m.mod_id
                };
                (id.as_str(), m)
            })
            .collect()
    }
    let (o, n) = (map(old), map(new));
    let mut c = Changes::default();
    let label = |m: &Mod| format!("{} {}", m.name, m.version);
    for (id, m) in &n {
        match o.get(id) {
            None => c.added.push(label(m)),
            Some(x) if x.version != m.version => {
                c.updated
                    .push((m.name.clone(), x.version.clone(), m.version.clone()))
            }
            _ => {}
        }
    }
    for (id, m) in &o {
        if !n.contains_key(id) {
            c.removed.push(label(m));
        }
    }
    c
}

/// Mixin file -> mod name, and mod id -> mod name.
pub fn names(s: &Session) -> (HashMap<String, String>, HashMap<String, String>) {
    fn walk(
        m: &Mod,
        top: &str,
        mixins: &mut HashMap<String, String>,
        ids: &mut HashMap<String, String>,
    ) {
        for c in &m.mixin_configs {
            mixins.entry(c.clone()).or_insert_with(|| top.to_string());
        }
        ids.entry(m.mod_id.clone())
            .or_insert_with(|| top.to_string());
        for j in &m.jar_jar_mods {
            walk(j, top, mixins, ids);
        }
    }
    let (mut mixins, mut ids) = (HashMap::new(), HashMap::new());
    // Mods first, so a library's id goes to the mod itself when it has its own jar.
    for m in &s.mods {
        ids.insert(m.mod_id.clone(), m.name.clone());
    }
    for m in &s.mods {
        walk(m, &m.name, &mut mixins, &mut ids);
    }
    (mixins, ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: u64, status: &str, mods: &[(&str, &str)]) -> Session {
        Session {
            timestamp: t * 1000,
            status: status.into(),
            mods: mods
                .iter()
                .map(|(n, v)| Mod {
                    mod_id: n.to_string(),
                    name: n.to_uppercase(),
                    version: v.to_string(),
                    mixin_configs: vec![format!("{n}.mixins.json")],
                    ..Default::default()
                })
                .collect(),
        }
    }

    #[test]
    fn compares_with_the_last_good_session() {
        let list = vec![
            s(300, "CRASHED", &[("a", "2"), ("c", "1")]),
            s(200, "CRASHED", &[("a", "2")]),
            s(
                100,
                "CLOSED_WITHOUT_CRASH_AFTER_JOIN",
                &[("a", "1"), ("b", "1")],
            ),
        ];
        let (c, at) = since_good(&list, 0).unwrap();
        assert_eq!(at, 100);
        assert_eq!(c.added, ["C 1"]);
        assert_eq!(c.removed, ["B 1"]);
        assert_eq!(
            c.updated,
            [("A".to_string(), "1".to_string(), "2".to_string())]
        );
        assert!(since_good(&list, 2).is_none());
        assert_eq!(session_for(&list, None, 250), Some(1));
        assert_eq!(session_for(&list, Some(205), 250), Some(1));
        // Crash Assistant was gone by then, or the launch died before it ran.
        assert_eq!(session_for(&list, Some(9000), 9500), None);
        assert_eq!(session_for(&list, None, 900_000), None);
        assert_eq!(names(&list[0]).0["c.mixins.json"], "C");
    }

    #[test]
    fn reads_the_file() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().join("local/crash_assistant/modlist_history");
        std::fs::create_dir_all(&h).unwrap();
        std::fs::write(
            h.join("1.json"),
            r#"{"schemaVersion":2,"timestamp":1000,"modsCount":1,"status":"CLOSED_WITHOUT_CRASH_AFTER_JOIN",
               "mods":[{"jarName":"x.jar","modId":"x","name":"X","version":"1","mixinConfigs":["x.mixins.json"],
               "jarJarMods":[{"jarName":"y.jar","modId":"y","mixinConfigs":["y.mixins.json"]}],"curseForgeHash":1}]}"#,
        )
        .unwrap();
        std::fs::write(h.join("2.json"), "broken").unwrap();
        let v = sessions(d.path());
        assert_eq!(v.len(), 1);
        assert!(v[0].ended_well());
        let (mixins, ids) = names(&v[0]);
        assert_eq!(mixins["y.mixins.json"], "X");
        assert_eq!(ids["y"], "X");
    }
}
