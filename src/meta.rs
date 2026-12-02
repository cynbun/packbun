//! Reads mod metadata out of jar files: fabric.mod.json, quilt.mod.json,
//! META-INF/mods.toml and META-INF/neoforge.mods.toml. Also spots resource
//! packs and shader packs by their layout.

use crate::model::{Kind, Loader};
use anyhow::{Context, Result};
use serde_json::Value;
use std::io::{Cursor, Read};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepKind {
    Required,
    Optional,
    /// Hard conflict: the game won't start (Fabric `breaks`, Forge `incompatible`).
    Breaks,
    /// Soft conflict: works but the author warns against it (Fabric `conflicts`, NeoForge `discouraged`).
    Conflicts,
}

#[derive(Debug, Clone)]
pub struct Dependency {
    pub id: String,
    pub kind: DepKind,
    /// Predicates. Fabric: list of OR'd predicates. Forge: one Maven range.
    pub ranges: Vec<String>,
    pub maven: bool,
    #[allow(dead_code)] // parsed for completeness, not used by any check yet
    pub client_only: bool,
}

impl Dependency {
    pub fn matches(&self, version: &str) -> bool {
        if self.maven {
            self.ranges
                .iter()
                .all(|r| crate::version::maven_matches(r, version))
        } else {
            crate::version::fabric_matches(&self.ranges, version)
        }
    }

    pub fn range_text(&self) -> String {
        if self.ranges.is_empty() {
            "any".into()
        } else {
            self.ranges.join(" or ")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JarEnv {
    Both,
    Client,
    Server,
}

#[derive(Debug, Clone)]
pub struct ModMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    pub loader: Loader,
    pub env: JarEnv,
    pub deps: Vec<Dependency>,
    /// Extra ids this mod satisfies (Fabric `provides`).
    pub provides: Vec<String>,
    /// Mixin config files declared, used to spot heavy mixin users.
    #[allow(dead_code)]
    pub mixins: Vec<String>,
    /// Mods bundled inside this jar (jar-in-jar).
    pub nested: Vec<ModMeta>,
}

#[derive(Debug, Clone)]
pub enum Detected {
    /// One jar can hold metadata for several loaders (multi-loader jars).
    Mod(Vec<ModMeta>),
    #[allow(dead_code)]
    ResourcePack {
        pack_format: Option<i64>,
    },
    ShaderPack,
    #[allow(dead_code)]
    DataPack {
        pack_format: Option<i64>,
    },
    Unknown,
}

impl Detected {
    pub fn kind(&self) -> Kind {
        match self {
            Detected::Mod(_) => Kind::Mod,
            Detected::ResourcePack { .. } => Kind::ResourcePack,
            Detected::ShaderPack => Kind::ShaderPack,
            Detected::DataPack { .. } => Kind::DataPack,
            Detected::Unknown => Kind::Other,
        }
    }

    pub fn for_loader(&self, loader: Loader) -> Option<&ModMeta> {
        match self {
            Detected::Mod(metas) => metas
                .iter()
                .find(|m| m.loader == loader)
                .or_else(|| metas.iter().find(|m| loader.accepts().contains(&m.loader))),
            _ => None,
        }
    }

    pub fn loaders(&self) -> Vec<Loader> {
        match self {
            Detected::Mod(m) => m.iter().map(|m| m.loader).collect(),
            _ => vec![],
        }
    }
}

pub fn inspect(bytes: &[u8]) -> Result<Detected> {
    inspect_depth(bytes, 0)
}

fn memo() -> &'static std::sync::Mutex<std::collections::HashMap<String, Detected>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Detected>>> =
        std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// Inspects a file and remembers the result by sha1 for this run.
pub fn inspect_cached(sha1: &str, bytes: &[u8]) -> Detected {
    if let Some(d) = cached(sha1) {
        return d;
    }
    let d = inspect(bytes).unwrap_or(Detected::Unknown);
    if !sha1.is_empty()
        && let Ok(mut m) = memo().lock()
    {
        m.insert(sha1.to_ascii_lowercase(), d.clone());
    }
    d
}

/// Result of an earlier `inspect_cached` call.
pub fn cached(sha1: &str) -> Option<Detected> {
    memo().lock().ok()?.get(&sha1.to_ascii_lowercase()).cloned()
}

fn inspect_depth(bytes: &[u8], depth: u8) -> Result<Detected> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("not a zip/jar file")?;
    let mut metas = Vec::new();

    let manifest_version = read_text(&mut zip, "META-INF/MANIFEST.MF").and_then(|m| {
        m.lines()
            .find_map(|l| l.strip_prefix("Implementation-Version:"))
            .map(|s| s.trim().to_string())
    });

    if let Some(text) = read_text(&mut zip, "fabric.mod.json")
        && let Ok(v) = serde_json::from_str::<Value>(&strip_json_comments(&text))
    {
        let mut m = parse_fabric(&v, Loader::Fabric);
        if depth < 3 {
            for nested in v["jars"].as_array().into_iter().flatten() {
                if let Some(p) = nested["file"].as_str()
                    && let Some(b) = read_bytes(&mut zip, p)
                    && let Ok(Detected::Mod(n)) = inspect_depth(&b, depth + 1)
                {
                    m.nested.extend(n);
                }
            }
        }
        metas.push(m);
    }
    if let Some(text) = read_text(&mut zip, "quilt.mod.json")
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        metas.push(parse_quilt(&v));
    }
    for (file, loader) in [
        ("META-INF/neoforge.mods.toml", Loader::NeoForge),
        ("META-INF/mods.toml", Loader::Forge),
    ] {
        if let Some(text) = read_text(&mut zip, file)
            && let Ok(v) = toml::from_str::<toml::Value>(&text)
        {
            let mut found = parse_forge(&v, loader, manifest_version.as_deref());
            if depth < 3 {
                let nested = forge_nested(&mut zip, depth);
                if let Some(first) = found.first_mut() {
                    first.nested.extend(nested);
                }
            }
            metas.extend(found);
        }
    }
    if !metas.is_empty() {
        return Ok(Detected::Mod(metas));
    }

    let has_shaders = zip_names(&zip).iter().any(|n| n.starts_with("shaders/"));
    if has_shaders {
        return Ok(Detected::ShaderPack);
    }
    if let Some(mcmeta) = read_text(&mut zip, "pack.mcmeta") {
        let fmt = serde_json::from_str::<Value>(&mcmeta)
            .ok()
            .and_then(|v| v["pack"]["pack_format"].as_i64());
        let has_data = zip_names(&zip).iter().any(|n| n.starts_with("data/"));
        let has_assets = zip_names(&zip).iter().any(|n| n.starts_with("assets/"));
        if has_data && !has_assets {
            return Ok(Detected::DataPack { pack_format: fmt });
        }
        return Ok(Detected::ResourcePack { pack_format: fmt });
    }
    Ok(Detected::Unknown)
}

fn forge_nested(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, depth: u8) -> Vec<ModMeta> {
    let names: Vec<String> = zip_names(zip)
        .into_iter()
        .filter(|n| n.starts_with("META-INF/jarjar/") && n.ends_with(".jar"))
        .collect();
    let mut out = Vec::new();
    for n in names {
        if let Some(b) = read_bytes(zip, &n)
            && let Ok(Detected::Mod(m)) = inspect_depth(&b, depth + 1)
        {
            out.extend(m);
        }
    }
    out
}

/// Entry names of a zip (zip 9 returns them as Results).
pub fn zip_names<R: std::io::Read + std::io::Seek>(zip: &zip::ZipArchive<R>) -> Vec<String> {
    zip.file_names()
        .filter_map(|n| n.ok().map(|c| c.into_owned()))
        .collect()
}

fn read_bytes(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let mut f = zip.by_name(name).ok()?;
    let mut buf = Vec::with_capacity((f.size() as usize).min(64 << 20));
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn read_text(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    read_bytes(zip, name).map(|b| {
        let s = String::from_utf8_lossy(&b).into_owned();
        s.trim_start_matches('\u{feff}').to_string()
    })
}

/// Fabric reads fabric.mod.json leniently, and plenty of mods rely on it:
/// `//` and `/* */` comments, raw newlines or tabs inside strings, trailing
/// commas. This turns that into strict JSON for serde_json.
fn strip_json_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut escape = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if in_str {
            if escape {
                escape = false;
                out.push(c);
            } else if c == '\\' {
                escape = true;
                out.push(c);
            } else if c == '"' {
                in_str = false;
                out.push(c);
            } else if c == '\n' {
                out.push_str("\\n");
            } else if c == '\r' {
                out.push_str("\\r");
            } else if c == '\t' {
                out.push_str("\\t");
            } else if (c as u32) < 0x20 {
                out.push(' ');
            } else {
                out.push(c);
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for n in chars.by_ref() {
                if n == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = ' ';
            for n in chars.by_ref() {
                if prev == '*' && n == '/' {
                    break;
                }
                prev = n;
            }
        } else if c == ',' {
            // Drop a trailing comma before } or ].
            let rest: String = chars.clone().take_while(|x| x.is_whitespace()).collect();
            let after = chars.clone().nth(rest.chars().count());
            if !matches!(after, Some('}') | Some(']')) {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn ranges_from(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => vec![],
    }
}

fn parse_fabric(v: &Value, loader: Loader) -> ModMeta {
    let mut deps = Vec::new();
    for (key, kind) in [
        ("depends", DepKind::Required),
        ("recommends", DepKind::Optional),
        ("suggests", DepKind::Optional),
        ("breaks", DepKind::Breaks),
        ("conflicts", DepKind::Conflicts),
    ] {
        if let Some(obj) = v[key].as_object() {
            for (id, r) in obj {
                deps.push(Dependency {
                    id: id.clone(),
                    kind: kind.clone(),
                    ranges: ranges_from(r),
                    maven: false,
                    client_only: false,
                });
            }
        }
    }
    let env = match v["environment"].as_str() {
        Some("client") => JarEnv::Client,
        Some("server") => JarEnv::Server,
        _ => JarEnv::Both,
    };
    let mixins = v["mixins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            m.as_str()
                .or_else(|| m["config"].as_str())
                .map(String::from)
        })
        .collect();
    ModMeta {
        id: v["id"].as_str().unwrap_or("").to_string(),
        name: v["name"]
            .as_str()
            .or(v["id"].as_str())
            .unwrap_or("")
            .to_string(),
        version: v["version"].as_str().unwrap_or("").to_string(),
        loader,
        env,
        deps,
        provides: v["provides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(String::from))
            .collect(),
        mixins,
        nested: vec![],
    }
}

fn parse_quilt(v: &Value) -> ModMeta {
    let q = &v["quilt_loader"];
    let mut deps = Vec::new();
    let mut add = |list: &Value, kind: DepKind| {
        for d in list.as_array().into_iter().flatten() {
            let (id, ranges, optional) = match d {
                Value::String(s) => (s.clone(), vec![], false),
                _ => (
                    d["id"].as_str().unwrap_or("").to_string(),
                    ranges_from(&d["versions"]),
                    d["optional"].as_bool().unwrap_or(false),
                ),
            };
            let id = id.split(':').next_back().unwrap_or(&id).to_string();
            deps.push(Dependency {
                id,
                kind: if optional {
                    DepKind::Optional
                } else {
                    kind.clone()
                },
                ranges,
                maven: false,
                client_only: false,
            });
        }
    };
    add(&q["depends"], DepKind::Required);
    add(&q["breaks"], DepKind::Breaks);
    let env = match v["minecraft"]["environment"].as_str() {
        Some("client") => JarEnv::Client,
        Some("dedicated_server") => JarEnv::Server,
        _ => JarEnv::Both,
    };
    ModMeta {
        id: q["id"].as_str().unwrap_or("").to_string(),
        name: q["metadata"]["name"]
            .as_str()
            .or(q["id"].as_str())
            .unwrap_or("")
            .to_string(),
        version: q["version"].as_str().unwrap_or("").to_string(),
        loader: Loader::Quilt,
        env,
        deps,
        provides: q["provides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().or(p["id"].as_str()).map(String::from))
            .collect(),
        mixins: vec![],
        nested: vec![],
    }
}

fn parse_forge(v: &toml::Value, loader: Loader, manifest_version: Option<&str>) -> Vec<ModMeta> {
    let mut out = Vec::new();
    let mods = v.get("mods").and_then(|m| m.as_array());
    for m in mods.into_iter().flatten() {
        let id = m
            .get("modId")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let mut version = m
            .get("version")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if version.contains("${") {
            version = manifest_version.unwrap_or("").to_string();
        }
        let name = m
            .get("displayName")
            .and_then(|x| x.as_str())
            .unwrap_or(&id)
            .to_string();
        let mut deps = Vec::new();
        let dep_list = v
            .get("dependencies")
            .and_then(|d| d.get(&id))
            .and_then(|d| d.as_array());
        for d in dep_list.into_iter().flatten() {
            let dep_id = d
                .get("modId")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let kind = match d.get("type").and_then(|x| x.as_str()) {
                Some(t) => match t.to_ascii_lowercase().as_str() {
                    "required" => DepKind::Required,
                    "optional" => DepKind::Optional,
                    "incompatible" => DepKind::Breaks,
                    "discouraged" => DepKind::Conflicts,
                    _ => DepKind::Optional,
                },
                None => {
                    if d.get("mandatory")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false)
                    {
                        DepKind::Required
                    } else {
                        DepKind::Optional
                    }
                }
            };
            let range = d
                .get("versionRange")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let side = d.get("side").and_then(|x| x.as_str()).unwrap_or("BOTH");
            deps.push(Dependency {
                id: dep_id,
                kind,
                ranges: if range.is_empty() {
                    vec![]
                } else {
                    vec![range]
                },
                maven: true,
                client_only: side.eq_ignore_ascii_case("CLIENT"),
            });
        }
        // Forge has no per-mod environment flag. A common convention is
        // displayTest = "IGNORE_ALL_VERSION" for client-only mods; it's a hint, not a rule.
        let env = JarEnv::Both;
        let mixins = v
            .get("mixins")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.get("config").and_then(|c| c.as_str()).map(String::from))
            .collect();
        out.push(ModMeta {
            id,
            name,
            version,
            loader,
            env,
            deps,
            provides: vec![],
            mixins,
            nested: vec![],
        });
    }
    out
}

/// Ids that are the platform, not a mod you can download.
pub fn is_platform_id(id: &str) -> bool {
    matches!(
        id,
        "minecraft"
            | "java"
            | "fabricloader"
            | "fabric-loader"
            | "quilt_loader"
            | "forge"
            | "neoforge"
            | "javafml"
            | "lowcodefml"
            | "mixinextras_neoforge"
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub fn make_jar(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts: zip::write::SimpleFileOptions = Default::default();
            for (name, body) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn reads_fabric_mod() {
        let jar = make_jar(&[(
            "fabric.mod.json",
            r#"{ "schemaVersion": 1, "id": "demo", "version": "1.2.0", "name": "Demo",
                 // a comment some mods have
                 "environment": "client",
                 "depends": { "fabricloader": ">=0.15", "minecraft": ["1.20.1", "1.20.2"], "fabric-api": "*" },
                 "breaks": { "optifabric": "*" } }"#,
        )]);
        let d = inspect(&jar).unwrap();
        let m = d.for_loader(Loader::Fabric).unwrap();
        assert_eq!(m.id, "demo");
        assert_eq!(m.env, JarEnv::Client);
        assert_eq!(m.deps.len(), 4);
        let mc = m.deps.iter().find(|d| d.id == "minecraft").unwrap();
        assert!(mc.matches("1.20.2"));
        assert!(!mc.matches("1.21"));
    }

    #[test]
    fn lenient_fabric_json() {
        let jar = make_jar(&[(
            "fabric.mod.json",
            "{ \"id\": \"lib\", \"version\": \"1\", \"description\": \"two\nlines\",\n  /* block */ \"depends\": { \"minecraft\": \"*\", }, }",
        )]);
        let d = inspect(&jar).unwrap();
        assert_eq!(d.for_loader(Loader::Fabric).unwrap().id, "lib");
    }

    #[test]
    fn reads_neoforge_mod() {
        let jar = make_jar(&[
            (
                "META-INF/neoforge.mods.toml",
                r#"modLoader="javafml"
loaderVersion="[4,)"
[[mods]]
modId="demo"
version="${file.jarVersion}"
displayName="Demo"
[[dependencies.demo]]
modId="neoforge"
type="required"
versionRange="[21.1,)"
side="BOTH"
[[dependencies.demo]]
modId="jei"
type="incompatible"
versionRange="[1,)"
side="CLIENT"
"#,
            ),
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\nImplementation-Version: 3.4.5\n",
            ),
        ]);
        let d = inspect(&jar).unwrap();
        let m = d.for_loader(Loader::NeoForge).unwrap();
        assert_eq!(m.version, "3.4.5");
        assert!(
            m.deps
                .iter()
                .any(|d| d.id == "jei" && d.kind == DepKind::Breaks)
        );
    }

    #[test]
    fn spots_packs() {
        let rp = make_jar(&[
            ("pack.mcmeta", r#"{"pack":{"pack_format":34}}"#),
            ("assets/x.png", ""),
        ]);
        assert!(matches!(
            inspect(&rp).unwrap(),
            Detected::ResourcePack {
                pack_format: Some(34)
            }
        ));
        let sp = make_jar(&[("shaders/final.fsh", "")]);
        assert!(matches!(inspect(&sp).unwrap(), Detected::ShaderPack));
    }
}
