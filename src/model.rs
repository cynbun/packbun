//! The pack model every format gets read into and written out of.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    Vanilla,
}

impl Loader {
    /// Name used by the Modrinth API (`loaders` facet).
    pub fn modrinth(self) -> &'static str {
        match self {
            Loader::Fabric => "fabric",
            Loader::Quilt => "quilt",
            Loader::Forge => "forge",
            Loader::NeoForge => "neoforge",
            Loader::Vanilla => "minecraft",
        }
    }

    /// Key in modrinth.index.json `dependencies`.
    pub fn mrpack_key(self) -> Option<&'static str> {
        match self {
            Loader::Fabric => Some("fabric-loader"),
            Loader::Quilt => Some("quilt-loader"),
            Loader::Forge => Some("forge"),
            Loader::NeoForge => Some("neoforge"),
            Loader::Vanilla => None,
        }
    }

    /// Prefix in CurseForge manifest `modLoaders[].id`, e.g. `fabric-0.16.9`.
    pub fn curseforge_prefix(self) -> Option<&'static str> {
        match self {
            Loader::Fabric => Some("fabric"),
            Loader::Quilt => Some("quilt"),
            Loader::Forge => Some("forge"),
            Loader::NeoForge => Some("neoforge"),
            Loader::Vanilla => None,
        }
    }

    /// CurseForge `modLoaderType` enum.
    pub fn curseforge_type(self) -> u32 {
        match self {
            Loader::Forge => 1,
            Loader::Fabric => 4,
            Loader::Quilt => 5,
            Loader::NeoForge => 6,
            Loader::Vanilla => 0,
        }
    }

    pub fn parse(s: &str) -> Option<Loader> {
        match s.to_ascii_lowercase().as_str() {
            "fabric" | "fabric-loader" => Some(Loader::Fabric),
            "quilt" | "quilt-loader" => Some(Loader::Quilt),
            "forge" => Some(Loader::Forge),
            "neoforge" | "neo" => Some(Loader::NeoForge),
            "vanilla" | "minecraft" => Some(Loader::Vanilla),
            _ => None,
        }
    }

    /// Loaders whose mods also run on this one.
    pub fn accepts(self) -> &'static [Loader] {
        match self {
            Loader::Quilt => &[Loader::Quilt, Loader::Fabric],
            Loader::Fabric => &[Loader::Fabric],
            Loader::Forge => &[Loader::Forge],
            Loader::NeoForge => &[Loader::NeoForge],
            Loader::Vanilla => &[],
        }
    }
}

impl fmt::Display for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
            Loader::Vanilla => "Vanilla",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mod,
    ResourcePack,
    ShaderPack,
    DataPack,
    Other,
}

impl Kind {
    pub fn from_path(path: &str) -> Kind {
        let p = path.replace('\\', "/").to_ascii_lowercase();
        if p.starts_with("mods/") {
            Kind::Mod
        } else if p.starts_with("resourcepacks/") {
            Kind::ResourcePack
        } else if p.starts_with("shaderpacks/") {
            Kind::ShaderPack
        } else if p.starts_with("datapacks/") || p.contains("/datapacks/") {
            Kind::DataPack
        } else {
            Kind::Other
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Kind::Mod => "mods",
            Kind::ResourcePack => "resourcepacks",
            Kind::ShaderPack => "shaderpacks",
            Kind::DataPack => "datapacks",
            Kind::Other => "",
        }
    }

    pub fn from_modrinth(s: &str) -> Kind {
        match s {
            "resourcepack" => Kind::ResourcePack,
            "shader" => Kind::ShaderPack,
            "datapack" => Kind::DataPack,
            _ => Kind::Mod,
        }
    }

    pub fn from_curseforge_class(id: u32) -> Kind {
        match id {
            12 => Kind::ResourcePack,
            6552 => Kind::ShaderPack,
            6945 => Kind::DataPack,
            _ => Kind::Mod,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::ResourcePack => "resource pack",
            Kind::ShaderPack => "shader pack",
            Kind::DataPack => "data pack",
            Kind::Other => "file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SideSupport {
    #[default]
    Required,
    Optional,
    Unsupported,
    Unknown,
}

impl SideSupport {
    pub fn parse(s: &str) -> SideSupport {
        match s {
            "required" => SideSupport::Required,
            "optional" => SideSupport::Optional,
            "unsupported" => SideSupport::Unsupported,
            _ => SideSupport::Unknown,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            SideSupport::Required => "required",
            SideSupport::Optional => "optional",
            SideSupport::Unsupported => "unsupported",
            SideSupport::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Env {
    pub client: SideSupport,
    pub server: SideSupport,
}

impl Env {
    pub fn client_only(self) -> bool {
        self.server == SideSupport::Unsupported
    }
    pub fn server_only(self) -> bool {
        self.client == SideSupport::Unsupported
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Hashes {
    pub sha1: Option<String>,
    pub sha512: Option<String>,
    /// CurseForge fingerprint (murmur2, whitespace stripped).
    pub murmur2: Option<u32>,
}

/// Where a file comes from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Source {
    pub modrinth: Option<ModrinthRef>,
    pub curseforge: Option<CurseForgeRef>,
    /// Direct download URLs (Modrinth CDN, GitHub, forgecdn...).
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthRef {
    pub project_id: String,
    pub version_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurseForgeRef {
    pub project_id: u64,
    pub file_id: u64,
}

/// One file in a pack: a mod jar, resource pack, shader pack...
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Path inside the instance, e.g. `mods/sodium-fabric-0.6.jar`.
    pub path: String,
    pub kind: Kind,
    /// Display name if known (project title), otherwise the file name.
    pub name: String,
    pub hashes: Hashes,
    pub size: Option<u64>,
    pub env: Env,
    pub source: Source,
    /// The file's bytes, when the pack carries it (overrides).
    #[serde(skip)]
    pub bytes: Option<Vec<u8>>,
    /// The file on disk, for instance folders (read on demand).
    #[serde(skip)]
    pub local: Option<std::path::PathBuf>,
    /// Project page, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// CurseForge manifest entries are only ids until the API fills them in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unresolved: bool,
    /// Marked optional in the pack (CurseForge `required: false`, mrpack env optional).
    pub optional: bool,
}

impl Entry {
    pub fn new(path: impl Into<String>) -> Entry {
        let path: String = path.into();
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Entry {
            kind: Kind::from_path(&path),
            path,
            name,
            hashes: Hashes::default(),
            size: None,
            env: Env::default(),
            source: Source::default(),
            bytes: None,
            local: None,
            page: None,
            unresolved: false,
            optional: false,
        }
    }

    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// `foo.jar.disabled`, the convention launchers use for switched-off mods.
    pub fn is_disabled(&self) -> bool {
        self.path.to_ascii_lowercase().ends_with(".disabled")
    }

    /// File contents if they are here without a download.
    pub fn local_bytes(&self) -> anyhow::Result<Option<Vec<u8>>> {
        if let Some(b) = &self.bytes {
            return Ok(Some(b.clone()));
        }
        if let Some(p) = &self.local {
            let b =
                std::fs::read(p).map_err(|e| anyhow::anyhow!("can't read {}: {e}", p.display()))?;
            return Ok(Some(b));
        }
        Ok(None)
    }

    pub fn has_local(&self) -> bool {
        self.bytes.is_some() || self.local.is_some()
    }

    /// Fills in hashes and size from the file contents.
    pub fn set_bytes_hashes(&mut self, bytes: &[u8]) {
        self.hashes = crate::hash::all(bytes);
        self.size = Some(bytes.len() as u64);
    }
}

/// An override file that isn't an identifiable mod/pack (configs, scripts, options.txt...).
#[derive(Debug, Clone)]
pub struct OverrideFile {
    pub path: String,
    pub side: OverrideSide,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideSide {
    Both,
    Client,
    Server,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Modrinth,
    CurseForge,
    Folder,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Format::Modrinth => "Modrinth (.mrpack)",
            Format::CurseForge => "CurseForge (.zip)",
            Format::Folder => "instance folder",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Pack {
    pub format: Format,
    pub name: String,
    pub version: String,
    pub author: String,
    pub summary: String,
    pub minecraft: String,
    pub loader: Loader,
    pub loader_version: String,
    pub entries: Vec<Entry>,
    pub overrides: Vec<OverrideFile>,
    /// Anything we read but don't model, kept so writing back loses nothing.
    pub extra: BTreeMap<String, serde_json::Value>,
    /// Where it was read from.
    pub origin: Option<std::path::PathBuf>,
    /// Every file an instance folder had when it was read. Changing the
    /// folder in place only ever deletes these.
    pub seen: std::collections::BTreeSet<String>,
}

impl Pack {
    pub fn mods(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.kind == Kind::Mod)
    }

    pub fn count(&self, kind: Kind) -> usize {
        self.entries.iter().filter(|e| e.kind == kind).count()
    }

    pub fn new(format: Format) -> Pack {
        Pack {
            format,
            name: String::new(),
            version: String::new(),
            author: String::new(),
            summary: String::new(),
            minecraft: String::new(),
            loader: Loader::Vanilla,
            loader_version: String::new(),
            entries: Vec::new(),
            overrides: Vec::new(),
            extra: BTreeMap::new(),
            origin: None,
            seen: Default::default(),
        }
    }

    /// `Fabric 0.16.9 on 1.21.1`
    pub fn platform(&self) -> String {
        let mc = if self.minecraft.is_empty() {
            "unknown MC"
        } else {
            &self.minecraft
        };
        if self.loader_version.is_empty() {
            format!("{} on {mc}", self.loader)
        } else {
            format!("{} {} on {mc}", self.loader, self.loader_version)
        }
    }
}
