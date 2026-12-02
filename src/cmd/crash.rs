//! Crash report and latest.log reader.

use crate::Global;
use crate::analyze::Ctx;
use crate::brand::BIN;
use crate::model::{Kind, Pack};
use crate::report::{self, Finding, Fix, Severity, bold, dim};
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Default, Serialize)]
pub struct Analysis {
    pub kind: String,
    pub minecraft: Option<String>,
    pub loader: Option<String>,
    pub java: Option<String>,
    pub description: Option<String>,
    pub exception: Option<String>,
    pub findings: Vec<Finding>,
    pub suspects: Vec<Suspect>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suspect {
    pub name: String,
    pub score: u32,
    pub reasons: Vec<String>,
}

const PLATFORM: &[&str] = &[
    "java.",
    "javax.",
    "jdk.",
    "sun.",
    "com.sun.",
    "net.minecraft.",
    "com.mojang.",
    "org.spongepowered.",
    "net.fabricmc.",
    "org.quiltmc.",
    "cpw.mods.",
    "net.minecraftforge.",
    "net.neoforged.",
    "org.lwjgl.",
    "io.netty.",
    "com.google.",
    "org.apache.",
    "it.unimi.",
    "org.objectweb.",
    "oshi.",
    "org.slf4j.",
    "kotlin.",
    "kotlinx.",
    "scala.",
    "com.llamalad7.mixinextras.",
    "org.openjdk.",
    "MC-BOOTSTRAP",
    "org.jline.",
    "com.electronwill.",
    "net.jodah.",
    "org.joml.",
    "com.ibm.",
    "knot",
    "TRANSFORMER",
];

const INJECTOR_PREFIXES: &[&str] = &[
    "handler",
    "redirect",
    "modify",
    "localvar",
    "wrapOperation",
    "wrapWithCondition",
    "modifyExpressionValue",
    "modifyReturnValue",
    "modifyReceiver",
    "modifyArg",
    "modifyArgs",
    "modifyVariable",
    "modifyConstant",
];

fn is_platform(pkg: &str) -> bool {
    let dotted = format!("{pkg}.");
    PLATFORM.iter().any(|p| dotted.starts_with(p))
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)? + i;
    Some(&s[i..j])
}

fn add_packages(map: &mut HashMap<String, Vec<String>>, label: &str, names: Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    for n in names {
        if !n.ends_with(".class") || n.starts_with("META-INF/") {
            continue;
        }
        let parts: Vec<&str> = n.split('/').collect();
        for depth in 2..=4.min(parts.len().saturating_sub(1)) {
            let p = parts[..depth].join(".");
            if seen.insert(p.clone()) {
                map.entry(p).or_default().push(label.to_string());
            }
        }
    }
}

/// Package -> mod name, built from the jars in a pack.
#[derive(Default)]
pub struct ClassMap {
    prefixes: HashMap<String, Vec<String>>,
    /// Mixin file -> mod, when Crash Assistant recorded it.
    mixins: HashMap<String, String>,
    /// Mod id -> mod, same source.
    ids: HashMap<String, String>,
}

impl ClassMap {
    pub fn from_pack(ctx: &Ctx, pack: &Pack) -> ClassMap {
        let mut prefixes: HashMap<String, Vec<String>> = HashMap::new();
        for e in pack.entries.iter().filter(|e| e.kind == Kind::Mod) {
            let bytes = e
                .local_bytes()
                .ok()
                .flatten()
                .or_else(|| e.hashes.sha1.as_ref().and_then(|h| ctx.net.cached_file(h)));
            let Some(bytes) = bytes else { continue };
            let Ok(zip) = zip::ZipArchive::new(std::io::Cursor::new(&bytes[..])) else {
                continue;
            };
            let label = crate::analyze::display_file_name(e);
            add_packages(&mut prefixes, &label, crate::meta::zip_names(&zip));
        }
        ClassMap {
            prefixes,
            ..Default::default()
        }
    }

    /// Same, from a mods folder on disk, reading only each jar's file list.
    pub fn from_folder(mods: &Path) -> ClassMap {
        let mut prefixes: HashMap<String, Vec<String>> = HashMap::new();
        for e in std::fs::read_dir(mods).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.to_ascii_lowercase().ends_with(".jar") {
                continue;
            }
            let Ok(f) = std::fs::File::open(e.path()) else {
                continue;
            };
            if let Ok(zip) = zip::ZipArchive::new(std::io::BufReader::new(f)) {
                let label = name[..name.len() - 4].to_string();
                add_packages(&mut prefixes, &label, crate::meta::zip_names(&zip));
            }
        }
        ClassMap {
            prefixes,
            ..Default::default()
        }
    }

    pub fn empty() -> ClassMap {
        ClassMap::default()
    }

    /// Takes over the exact names from a Crash Assistant session.
    pub fn learn(&mut self, s: &crate::assistant::Session) {
        (self.mixins, self.ids) = crate::assistant::names(s);
    }

    fn mixin_mod(&self, cfg: &str) -> String {
        self.mixins
            .get(cfg)
            .cloned()
            .unwrap_or_else(|| mixin_config_mod(cfg))
    }

    fn id_name(&self, id: &str) -> String {
        self.ids.get(id).cloned().unwrap_or_else(|| id.to_string())
    }

    fn owner(&self, pkg: &str) -> Option<&str> {
        let parts: Vec<&str> = pkg.split('.').collect();
        for depth in (2..=4.min(parts.len())).rev() {
            let p = parts[..depth].join(".");
            if let Some(o) = self.prefixes.get(&p)
                && o.len() == 1
            {
                return Some(&o[0]);
            }
        }
        None
    }
}

/// A readable guess at the mod behind a package: `me.jellysquid.mods.sodium` -> `sodium`.
fn guess_from_package(pkg: &str) -> String {
    let parts: Vec<&str> = pkg.split('.').collect();
    const GENERIC: &[&str] = &[
        "com",
        "net",
        "org",
        "io",
        "me",
        "dev",
        "de",
        "fr",
        "uk",
        "co",
        "github",
        "gitlab",
        "mod",
        "mods",
        "mixin",
        "mixins",
        "common",
        "core",
        "client",
        "fabric",
        "forge",
        "neoforge",
        "quilt",
        "api",
        "impl",
        "minecraft",
        "main",
        "xyz",
        "info",
        "pl",
        "ru",
        "cn",
        "tk",
        "ml",
        "top",
        "site",
        "fun",
        "moe",
        "gg",
    ];
    let mut cands: Vec<&str> = parts
        .iter()
        .take(4)
        .copied()
        .filter(|p| !GENERIC.contains(&p.to_ascii_lowercase().as_str()) && p.len() > 2)
        .collect();
    // The author's name usually comes before the mod name.
    if cands.len() >= 2 {
        cands.remove(0);
    }
    cands
        .first()
        .map(|s| s.to_string())
        .unwrap_or_else(|| pkg.to_string())
}

fn frame_package(line: &str) -> Option<(String, String)> {
    let l = line.trim_start();
    let rest = l.strip_prefix("at ")?;
    let call = rest.split('(').next()?;
    let call = call.rsplit('/').next().unwrap_or(call); // module/ prefix
    let (class_path, method) = call.rsplit_once('.')?;
    let pkg = class_path
        .rsplit_once('.')
        .map(|(p, _)| p)
        .unwrap_or(class_path);
    Some((pkg.to_string(), method.to_string()))
}

fn mixin_owner(method: &str) -> Option<String> {
    let parts: Vec<&str> = method.split('$').collect();
    if parts.len() >= 4 && INJECTOR_PREFIXES.iter().any(|p| parts[0] == *p) {
        let id = parts[2];
        if !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Some(id.to_string());
        }
    }
    None
}

/// `sodium.mixins.json` -> `sodium`, `mixins.create.json` -> `create`
fn mixin_config_mod(cfg: &str) -> String {
    let base = cfg.trim_end_matches(".json");
    let parts: Vec<&str> = base
        .split(['.', '-', '_'])
        .filter(|p| {
            !matches!(
                *p,
                "mixins"
                    | "mixin"
                    | "client"
                    | "common"
                    | "fabric"
                    | "forge"
                    | "neoforge"
                    | "compat"
                    | "accessor"
                    | "accessors"
                    | "init"
            )
        })
        .collect();
    parts
        .first()
        .map(|s| s.to_string())
        .unwrap_or_else(|| base.to_string())
}

fn mixin_configs(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in line.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ':' | '[' | ']' | '{' | '}' | '(' | ')' | '\'' | '"'
            )
    }) {
        let t = tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_' && c != '-');
        if t.ends_with(".json") && t.contains("mixin") {
            out.push(t.to_string());
        }
    }
    out
}

pub fn analyze_text(text: &str, classes: &ClassMap) -> Analysis {
    let mut a = Analysis {
        kind: if text.contains("---- Minecraft Crash Report ----") {
            "crash report".into()
        } else {
            "log".into()
        },
        ..Default::default()
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut scores: BTreeMap<String, Suspect> = BTreeMap::new();
    let mut blame = |name: &str, score: u32, reason: String| {
        let s = scores.entry(name.to_string()).or_insert_with(|| Suspect {
            name: name.to_string(),
            score: 0,
            reasons: vec![],
        });
        s.score += score;
        if !s.reasons.contains(&reason) && s.reasons.len() < 4 {
            s.reasons.push(reason);
        }
    };

    for l in &lines {
        let t = l.trim();
        if a.minecraft.is_none() {
            if let Some(v) = t.strip_prefix("Minecraft Version: ") {
                a.minecraft = Some(v.trim().to_string());
            } else if let Some(rest) = between(t, "Loading Minecraft ", " with ") {
                a.minecraft = Some(rest.to_string());
                a.loader = t.split(" with ").nth(1).map(|s| s.trim().to_string());
            }
        }
        if a.java.is_none()
            && let Some(v) = t.strip_prefix("Java Version: ")
        {
            a.java = Some(v.trim().to_string());
        }
        if a.description.is_none()
            && let Some(v) = t.strip_prefix("Description: ")
        {
            a.description = Some(v.trim().to_string());
        }
        if a.loader.is_none() {
            for (needle, name) in [
                ("Fabric Loader ", "Fabric"),
                ("--fml.neoForgeVersion", "NeoForge"),
                ("--fml.forgeVersion", "Forge"),
                ("Quilt Loader ", "Quilt"),
            ] {
                if t.contains(needle) {
                    a.loader = Some(name.to_string());
                }
            }
        }
    }

    // First exception and its causes.
    let mut first_exc = None;
    for (n, l) in lines.iter().enumerate() {
        let t = l.trim();
        let looks = (t.contains("Exception") || t.contains("Error"))
            && !t.starts_with("at ")
            && t.contains(':')
            && (t.starts_with("java.")
                || t.starts_with("Caused by:")
                || t.contains("Exception:")
                || t.contains("Error:"));
        if looks
            && first_exc.is_none()
            && lines
                .get(n + 1)
                .is_some_and(|x| x.trim_start().starts_with("at "))
        {
            first_exc = Some(n);
            a.exception = Some(report::clip(t, 300));
        }
    }

    // Fabric: incompatible mod set.
    for l in &lines {
        let t = l.trim().trim_start_matches("- ").trim();
        if t.starts_with("Mod '")
            && (t.contains(" requires ")
                || t.contains(" is incompatible with ")
                || t.contains(" conflicts with "))
        {
            let who = between(t, "Mod '", "'").unwrap_or("?").to_string();
            let missing = t.contains("which is missing");
            let incompatible = t.contains("incompatible") || t.contains("conflicts");
            let (code, title) = if missing {
                (
                    "missing-dependency",
                    format!("{who} is missing a dependency"),
                )
            } else if incompatible {
                (
                    "incompatible",
                    format!("{who} is incompatible with another mod"),
                )
            } else {
                (
                    "version-mismatch",
                    format!("{who} needs a different version of a dependency"),
                )
            };
            let mut f = Finding::new(Severity::Error, code, title).detail(t.to_string());
            if missing {
                let dep = t
                    .split(" of mod '")
                    .nth(1)
                    .and_then(|s| s.split('\'').next())
                    .unwrap_or("");
                if !dep.is_empty() {
                    f = f
                        .hint(format!(
                            "Add {dep}: `{BIN} add <pack> <slug>` or `{BIN} search \"{dep}\"`"
                        ))
                        .fix(Fix::Add(dep.to_string()));
                }
            } else if incompatible {
                f = f.hint("Remove one of the two mods, or find versions that work together.");
            } else {
                f = f
                    .hint(format!(
                        "Update the mods involved (`{BIN} updates <pack>`)."
                    ))
                    .fix(Fix::Updates);
            }
            a.findings.push(f);
            blame(&who, 30, "named by the loader's dependency check".into());
        }
        let dashed = l.trim().starts_with("- ");
        if !dashed {
            continue;
        }
        if let Some(rest) = t.strip_prefix("Install ") {
            a.findings.push(Finding::new(
                Severity::Tip,
                "loader-suggestion",
                format!("The loader suggests: install {rest}"),
            ));
        }
        if let Some(rest) = t.strip_prefix("Replace ") {
            a.findings.push(Finding::new(
                Severity::Tip,
                "loader-suggestion",
                format!("The loader suggests: replace {rest}"),
            ));
        }
        if let Some(rest) = t.strip_prefix("Remove ") {
            a.findings.push(Finding::new(
                Severity::Tip,
                "loader-suggestion",
                format!("The loader suggests: remove {rest}"),
            ));
        }
    }

    // Forge / NeoForge missing dependencies.
    for l in &lines {
        let t = l.trim();
        if t.starts_with("Mod ID: '") && t.contains("Requested by:") {
            let id = between(t, "Mod ID: '", "'").unwrap_or("?");
            let by = between(t, "Requested by: '", "'").unwrap_or("?");
            let range = between(t, "Expected range: '", "'").unwrap_or("any");
            let actual = between(t, "Actual version: '", "'").unwrap_or("?");
            let missing = actual.contains("MISSING");
            a.findings.push(
                Finding::new(
                    Severity::Error,
                    if missing {
                        "missing-dependency"
                    } else {
                        "version-mismatch"
                    },
                    if missing {
                        format!("{by} needs {id} {range}, which isn't installed")
                    } else {
                        format!("{by} needs {id} {range}, but {actual} is installed")
                    },
                )
                .hint(if missing {
                    format!("`{BIN} add <pack> {id}`")
                } else {
                    format!("Update {id} or {by}.")
                }),
            );
            if missing && let Some(f) = a.findings.last_mut() {
                f.fix = Some(Fix::Add(id.to_string()));
            }
            blame(by, 25, format!("requires {id}"));
        }
        if t.starts_with("Mod ") && t.contains(" requires ") && !t.starts_with("Mod '") {
            // NeoForge 20.4+: "Mod foo requires bar 1.2 or above"
            a.findings.push(Finding::new(
                Severity::Error,
                "missing-dependency",
                t.to_string(),
            ));
        }
        if t.contains("Found duplicate mods")
            || t.contains("DuplicateModsFoundException")
            || t.contains("Duplicate mods found")
        {
            a.findings.push(
                Finding::new(
                    Severity::Error,
                    "duplicate-mod",
                    "The same mod is installed twice",
                )
                .detail(t.to_string())
                .hint(format!(
                    "`{BIN} check <pack>` lists the duplicates; keep the newest."
                ))
                .fix(Fix::Check),
            );
        }
        if t.starts_with("Mod ID: '") && t.contains("from mod files:") {
            a.findings.push(Finding::new(
                Severity::Error,
                "duplicate-mod",
                format!("Duplicate: {t}"),
            ));
        }
    }

    // Mixin problems.
    for (n, l) in lines.iter().enumerate() {
        let t = l.trim();
        let mixin_err = [
            "Mixin apply failed",
            "Mixin apply for mod",
            "MixinApplyError",
            "InvalidInjectionException",
            "InvalidMixinException",
            "MixinTransformerError",
            "Critical injection failure",
            "InjectionError",
            "MixinPreProcessorException",
        ]
        .iter()
        .any(|k| t.contains(k));
        if !mixin_err {
            continue;
        }
        let mut configs = mixin_configs(t);
        if configs.is_empty()
            && let Some(next) = lines.get(n + 1)
        {
            configs = mixin_configs(next);
        }
        let from_mod = between(t, "from mod ", " ")
            .or_else(|| between(t, "for mod ", " "))
            .map(|s| {
                s.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                    .to_string()
            });
        let who = from_mod
            .clone()
            .map(|id| classes.id_name(&id))
            .or_else(|| configs.first().map(|c| classes.mixin_mod(c)));
        let title = match &who {
            Some(w) => format!("Mixin failure in {w}"),
            None => "Mixin failure".to_string(),
        };
        if a.findings.iter().any(|f| f.title == title) {
            continue;
        }
        a.findings.push(
            Finding::new(Severity::Error, "mixin", title)
                .detail(report::clip(t, 300))
                .hint("Usually a version mismatch: this mod expects different code than another mod or Minecraft version provides. Update it, or check its issue tracker for the other mod named in the error."),
        );
        if let Some(w) = who {
            blame(&w, 40, "its mixin failed to apply".into());
        }
    }

    // Java, memory, graphics.
    let all = text;
    if all.contains("UnsupportedClassVersionError")
        || all.contains("has been compiled by a more recent version of the Java Runtime")
    {
        let need = between(all, "(class file version ", ")")
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.parse::<u32>().ok())
            .map(|v| v.saturating_sub(44));
        a.findings.push(
            Finding::new(Severity::Error, "java-version", "A mod or the loader needs a newer Java")
                .hint(match need {
                    Some(j) => format!("Run the game with Java {j} or newer."),
                    None => "Use the Java version the Minecraft version expects (21 for 1.20.5+, 17 for 1.18-1.20.4).".into(),
                }),
        );
    }
    if all.contains("java.lang.OutOfMemoryError") {
        a.findings.push(
            Finding::new(Severity::Error, "memory", "The game ran out of memory")
                .hint(format!("Give it more with -Xmx (`{BIN} optimize <pack>` suggests a size). If it already has plenty, a mod may be leaking memory."))
                .fix(Fix::Optimize),
        );
    }
    let gpu = [
        "atio6axx",
        "atioglxx",
        "nvoglv",
        "ig9icd",
        "ig7icd",
        "ig8icd",
        "ig75icd",
        "amdxc64",
        "libnvidia-glcore",
    ];
    if (all.contains("EXCEPTION_ACCESS_VIOLATION") || all.contains("SIGSEGV"))
        && gpu.iter().any(|g| all.contains(g))
    {
        a.findings.push(
            Finding::new(Severity::Error, "gpu-driver", "The crash happened inside the graphics driver")
                .hint("Update the GPU driver. If it keeps happening, try without shaders or rendering mods to narrow it down."),
        );
    }
    if all.contains("Pixel format not accelerated")
        || all.contains("GLFW error 65542")
        || all.contains("WGL: The driver does not appear to support OpenGL")
    {
        a.findings.push(
            Finding::new(Severity::Error, "opengl", "No usable OpenGL driver")
                .hint("Install the GPU vendor's driver (not the generic Windows one), and on laptops make sure Java uses the dedicated GPU."),
        );
    }
    for l in &lines {
        let t = l.trim();
        // Mixin says this for every optional target whose mod isn't there.
        if t.contains("Error loading class: ") {
            continue;
        }
        for key in [
            "java.lang.NoClassDefFoundError: ",
            "java.lang.ClassNotFoundException: ",
        ] {
            if let Some(cls) = t.split(key).nth(1) {
                let cls = cls
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .replace('/', ".");
                if cls.is_empty() || is_platform(&cls) && !cls.starts_with("net.minecraft.") {
                    continue;
                }
                let title = format!("Class {cls} wasn't found");
                if a.findings.iter().any(|f| f.title == title) {
                    continue;
                }
                let pkg = cls.rsplit_once('.').map(|(p, _)| p).unwrap_or(&cls);
                let hint = if cls.starts_with("net.minecraft.") {
                    "A mod was built for a different Minecraft version. Check the stack trace below for which one.".to_string()
                } else {
                    let owner = classes
                        .owner(pkg)
                        .map(String::from)
                        .unwrap_or_else(|| guess_from_package(pkg));
                    format!(
                        "Something needs '{owner}' (package {pkg}), and it's missing or the wrong version."
                    )
                };
                a.findings
                    .push(Finding::new(Severity::Error, "missing-class", title).hint(hint));
            }
        }
    }

    // Forge "Suspected Mods" section.
    for (n, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.starts_with("Suspected Mod") {
            let inline = t.split(':').nth(1).map(str::trim).unwrap_or("");
            if !inline.is_empty() && inline != "None" && inline != "NONE" {
                blame(
                    inline.split(',').next().unwrap_or(inline).trim(),
                    50,
                    "listed as suspected by the crash report".into(),
                );
            }
            for next in lines.iter().skip(n + 1).take(10) {
                let s = next.trim();
                if s.is_empty() || s.starts_with("Stacktrace") || s.starts_with("--") {
                    break;
                }
                let name = s.split(", Version").next().unwrap_or(s).trim();
                if !name.is_empty() && !name.eq_ignore_ascii_case("none") {
                    blame(name, 50, "listed as suspected by the crash report".into());
                }
            }
        }
    }

    // Stack frames.
    if let Some(start) = first_exc {
        let mut weight = 12u32;
        for l in lines.iter().skip(start + 1).take(400) {
            let t = l.trim();
            if t.starts_with("Caused by:") {
                weight = 14; // deeper causes matter more
                continue;
            }
            if !t.starts_with("at ") {
                if !t.starts_with("...") && !t.is_empty() && !t.starts_with("Caused by") {
                    break;
                }
                continue;
            }
            // Forge frames carry the jar: ~[sodium-0.5.jar%23123!/:?]
            let jar = between(t, "~[", "]")
                .or_else(|| between(t, "[", "]"))
                .map(|s| s.split(['%', '!', ':']).next().unwrap_or(s).to_string())
                .filter(|j| {
                    j.ends_with(".jar")
                        && !j.starts_with("minecraft")
                        && !j.contains("forge-")
                        && !j.contains("neoforge-")
                        && !j.starts_with("client-")
                        && !j.starts_with("server-")
                        && !j.contains("fmlloader")
                        && !j.contains("mixin")
                        && !j.contains("modlauncher")
                        && !j.contains("securejarhandler")
                        && !j.contains("bootstraplauncher")
                        && !j.contains("eventbus")
                });
            for cfg in mixin_configs(t) {
                blame(
                    &classes.mixin_mod(&cfg),
                    weight / 2 + 1,
                    format!("{cfg} touched a method in the stack trace"),
                );
            }
            if let Some((pkg, method)) = frame_package(t) {
                if let Some(id) = mixin_owner(&method) {
                    blame(
                        &classes.id_name(&id),
                        weight + 6,
                        "its mixin code is in the stack trace".into(),
                    );
                }
                if !is_platform(&pkg) {
                    let name = jar
                        .clone()
                        .map(|j| j.trim_end_matches(".jar").to_string())
                        .or_else(|| classes.owner(&pkg).map(String::from))
                        .unwrap_or_else(|| classes.id_name(&guess_from_package(&pkg)));
                    blame(
                        &name,
                        weight,
                        format!("code from {pkg} is in the stack trace"),
                    );
                }
            }
            weight = weight.saturating_sub(1).max(1);
        }
    }

    let mut suspects: Vec<Suspect> = scores.into_values().collect();
    suspects.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
    suspects.truncate(6);
    a.suspects = suspects;
    a
}

/// Logs bigger than this are cut: the start and the end are what matters.
const HEAD: usize = 6 * 1024 * 1024;
const TAIL: usize = 18 * 1024 * 1024;

/// Reads a crash report or log file, also a packed one (`2026-12-01-1.log.gz`).
pub fn read_log(log: &Path) -> Result<String> {
    ends_of(log, HEAD, TAIL)
}

/// The first `head` and last `tail` bytes of a log, or all of it when it's
/// smaller. Never holds much more than that in memory.
pub fn ends_of(log: &Path, head: usize, tail: usize) -> Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let bad = |e: std::io::Error| {
        anyhow::anyhow!(
            "can't read {}: {e}. Crash reports are in crash-reports/, the last log is logs/latest.log in the game folder.",
            log.display()
        )
    };
    let mut f = std::fs::File::open(log).map_err(bad)?;
    let mut magic = [0u8; 2];
    let packed = f.read(&mut magic).map_err(bad)? == 2 && magic == [0x1f, 0x8b];
    f.seek(SeekFrom::Start(0)).map_err(bad)?;
    let mut start = Vec::new();
    let mut end = Vec::new();
    if packed {
        let mut r = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(f));
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = r
                .read(&mut buf)
                .map_err(|e| anyhow::anyhow!("can't unpack {}: {e}", log.display()))?;
            if n == 0 {
                break;
            }
            let take = n.min(head - start.len());
            start.extend_from_slice(&buf[..take]);
            end.extend_from_slice(&buf[take..n]);
            if end.len() > 2 * tail {
                end.drain(..end.len() - tail);
            }
        }
    } else {
        let len = f.metadata().map_err(bad)?.len();
        let whole = len <= (head + tail) as u64;
        let first = if whole { len } else { head as u64 };
        f.by_ref()
            .take(first)
            .read_to_end(&mut start)
            .map_err(bad)?;
        if !whole {
            f.seek(SeekFrom::Start(len - tail as u64)).map_err(bad)?;
            f.take(tail as u64).read_to_end(&mut end).map_err(bad)?;
            start.push(b'\n');
        }
    }
    if end.len() > tail {
        end.drain(..end.len() - tail);
        start.push(b'\n');
    }
    start.extend_from_slice(&end);
    Ok(String::from_utf8_lossy(&start).into_owned())
}

/// Ids of logs shared on mclo.gs, which is where Crash Assistant uploads to.
pub fn shared_logs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split("mclo.gs/").skip(1) {
        let id: String = part
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if (4..=40).contains(&id.len()) && !out.contains(&id) {
            out.push(id);
        }
    }
    out.truncate(8);
    out
}

/// Gets shared logs and puts crash reports first, the way they'd be read.
pub fn fetch_shared(ctx: &Ctx, ids: &[String]) -> Result<String> {
    let mut texts = Vec::new();
    for id in ids {
        ctx.net.monitor.hint("getting shared logs from mclo.gs");
        let t = ctx
            .net
            .get_text(&format!("https://api.mclo.gs/1/raw/{id}"))
            .map_err(|e| anyhow::anyhow!("couldn't get mclo.gs/{id}: {e:#}"))?;
        texts.push(t);
    }
    texts.sort_by_key(|t| !t.contains("---- Minecraft Crash Report ----"));
    Ok(texts.join("\n\n"))
}

/// Everything known about one log of an installed instance.
pub struct Reading {
    pub analysis: Analysis,
    pub log: std::path::PathBuf,
    /// How many sessions Crash Assistant has on record, and how this one ended.
    pub assistant: Option<(usize, String)>,
}

/// Reads a log together with what Crash Assistant wrote next to it. `log` is
/// None to pick the best one in the game folder.
pub fn read_instance(game: &Path, log: Option<&Path>, mut classes: ClassMap) -> Result<Reading> {
    use crate::launchers::{LogKind, best_log, logs, session_start};
    let all = logs(game);
    let picked = match log {
        Some(l) => all.iter().find(|x| x.path == l),
        None => best_log(&all),
    };
    let log = match (log, picked) {
        (Some(l), _) => l.to_path_buf(),
        (None, Some(p)) => p.path.clone(),
        (None, None) => anyhow::bail!(
            "there are no logs or crash reports in {}. Start the game once, or pick another folder.",
            game.display()
        ),
    };
    let crash = picked.is_some_and(|p| matches!(p.kind, LogKind::CrashReport | LogKind::JavaCrash));
    // Does this log come from the last time the game ran?
    let last = session_start(&all);
    let recent = picked.is_some_and(|p| match p.kind {
        LogKind::Older => false,
        LogKind::CrashReport | LogKind::JavaCrash => last.is_some_and(|t| p.modified >= t),
        _ => true,
    });
    let sessions = crate::assistant::sessions(game);
    let n = picked
        .and_then(|p| {
            let start = last.filter(|_| recent);
            crate::assistant::session_for(&sessions, start, p.modified)
        })
        // A session that ended well can't have written a crash report.
        .filter(|&n| !(crash && sessions[n].ended_well()));
    if let Some(n) = n {
        classes.learn(&sessions[n]);
    }
    let mut text = read_log(&log)?;
    // The error output often has the one line that explains a silent crash.
    // It's written anew each time, so it belongs to the newest session only.
    if recent
        && picked.is_some_and(|p| p.kind != LogKind::Stderr)
        && let Some(e) = all.iter().find(|l| l.kind == LogKind::Stderr)
        && last.is_none_or(|t| e.modified + 60 >= t)
    {
        text.push_str("\n\n");
        text.push_str(&read_log(&e.path).unwrap_or_default());
    }
    let mut analysis = analyze_text(&text, &classes);
    if n.is_some_and(|n| sessions[n].ended_well()) {
        let mut f = Finding::new(
            Severity::Info,
            "ended-normally",
            "Crash Assistant says this session ended normally",
        );
        if !analysis.findings.is_empty() || !analysis.suspects.is_empty() {
            f = f.detail("What's listed here are errors the game got over. They may explain something that didn't work, not a crash.");
        }
        analysis.findings.insert(0, f);
    }
    if let Some(n) = n
        && !sessions[n].ended_well()
        && let Some((c, when)) = crate::assistant::since_good(&sessions, n)
    {
        analysis.findings.push(changes_finding(&c, when));
    }
    Ok(Reading {
        analysis,
        log,
        assistant: n.map(|n| (sessions.len(), sessions[n].status.clone())),
    })
}

fn changes_finding(c: &crate::assistant::Changes, when: u64) -> Finding {
    let ago = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs().saturating_sub(when))
        .unwrap_or(0);
    let ago = report::ago(ago);
    if c.is_empty() {
        return Finding::new(
            Severity::Info,
            "unchanged-since-good",
            format!("The mods are the same as in the last session that ended normally ({ago})"),
        )
        .detail("So a config change, the world, Java or the graphics driver is more likely than a mod update.")
        ;
    }
    let mut lines: Vec<String> = c.added.iter().map(|m| format!("added {m}")).collect();
    lines.extend(c.updated.iter().map(|(n, a, b)| format!("{n}: {a} -> {b}")));
    lines.extend(c.removed.iter().map(|m| format!("removed {m}")));
    let total = lines.len();
    if total > 40 {
        lines.truncate(40);
        lines.push(format!("...and {} more", total - 40));
    }
    Finding::new(
        Severity::Warn,
        "changed-since-good",
        format!(
            "{} since the last session that ended normally ({ago})",
            report::plural(total, "mod change")
        ),
    )
    .detail(lines.join("\n"))
    .hint(
        "Start with these. Undo them one by one, or half at a time, to find the one that matters.",
    )
}

pub fn run(ctx: &Ctx, g: &Global, log: &Path, pack: Option<&Path>, json: bool) -> Result<i32> {
    let classes = match pack {
        Some(p) => {
            let pk = super::load(g, p)?;
            ClassMap::from_pack(ctx, &pk)
        }
        None if log.is_dir() => ClassMap::from_pack(ctx, &super::load(g, log)?),
        None => ClassMap::empty(),
    };
    let dir = log.is_dir();
    let mut assistant = None;
    let mut log = log.to_path_buf();
    let a = if dir {
        let r = read_instance(&crate::launchers::game_dir(&log), None, classes)?;
        log = r.log;
        assistant = r.assistant;
        r.analysis
    } else {
        analyze_text(&read_log(&log)?, &classes)
    };
    if json {
        report::json_out(&a)?;
        return Ok(0);
    }
    report::header(&format!(
        "{} crash: {} ({})",
        crate::brand::NAME,
        log.display(),
        a.kind
    ));
    let mut facts = Vec::new();
    if let Some(v) = &a.minecraft {
        facts.push(format!("Minecraft {v}"));
    }
    if let Some(v) = &a.loader {
        facts.push(v.clone());
    }
    if let Some(v) = &a.java {
        facts.push(format!("Java {v}"));
    }
    if !facts.is_empty() {
        println!("{}", dim(&facts.join(", ")));
    }
    if let Some((n, status)) = &assistant {
        println!(
            "{}",
            dim(&format!(
                "Crash Assistant: {} on record, this one: {status}",
                report::plural(*n, "session")
            ))
        );
    }
    if let Some(d) = &a.description {
        println!("Description: {d}");
    }
    if let Some(e) = &a.exception {
        println!("Error: {e}");
    }
    println!();
    if a.findings.is_empty() {
        println!("No known crash pattern matched.");
    } else {
        report::print_findings(&a.findings);
    }
    if !a.suspects.is_empty() {
        report::section("Likely involved (most likely first)");
        for s in &a.suspects {
            println!("  {}  {}", bold(&s.name), dim(&s.reasons.join("; ")));
        }
        println!();
        println!(
            "{}",
            dim(
                "The top name is where the error surfaced, not always the cause. Try removing or updating it first."
            )
        );
    } else if a.findings.is_empty() {
        println!(
            "{}",
            dim(
                "Nothing in the stack trace points at a mod. Share the full log with the pack author or the mod's issue tracker."
            )
        );
    }
    if pack.is_none() && !dir && !a.suspects.is_empty() {
        println!(
            "{}",
            dim("Pass --pack <pack> to map class names to the exact jar.")
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_with_crash_assistant() {
        use std::io::Write;
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        let h = g.join("local/crash_assistant/modlist_history");
        std::fs::create_dir_all(&h).unwrap();
        std::fs::create_dir_all(g.join("logs")).unwrap();
        let s = |t: u64, st: &str, v: &str| {
            format!(
                r#"{{"timestamp":{t},"status":"{st}","mods":[{{"modId":"shiny","name":"Shiny Things","version":"{v}","mixinConfigs":["odd.mixins.json"]}}]}}"#
            )
        };
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let (old, new) = (now - 900_000, now - 60_000);
        std::fs::write(
            h.join(format!("{old}.json")),
            s(old, "CLOSED_WITHOUT_CRASH", "1"),
        )
        .unwrap();
        std::fs::write(h.join(format!("{new}.json")), s(new, "CRASHED", "2")).unwrap();
        std::fs::write(
            g.join("logs/latest.log"),
            "Mixin apply failed odd.mixins.json:Foo -> net.minecraft.Bar\n",
        )
        .unwrap();
        std::fs::write(
            g.join("logs/stderr_stream.log"),
            "java.lang.OutOfMemoryError: Java heap space\n",
        )
        .unwrap();
        let r = read_instance(g, None, ClassMap::empty()).unwrap();
        assert_eq!(r.analysis.suspects[0].name, "Shiny Things");
        let codes: Vec<&str> = r
            .analysis
            .findings
            .iter()
            .map(|f| f.code.as_str())
            .collect();
        assert!(codes.contains(&"memory"), "{codes:?}");
        assert!(codes.contains(&"changed-since-good"), "{codes:?}");
        assert_eq!(r.assistant.unwrap().0, 2);

        let big = g.join("big.log");
        std::fs::write(&big, format!("first\n{}last", "x\n".repeat(50_000))).unwrap();
        let t = ends_of(&big, 100, 200).unwrap();
        assert!(t.starts_with("first") && t.ends_with("last") && t.len() < 400);

        let gz = g.join("logs/old.log.gz");
        let mut w = flate2::write::GzEncoder::new(
            std::fs::File::create(&gz).unwrap(),
            flate2::Compression::fast(),
        );
        w.write_all(b"hello").unwrap();
        w.finish().unwrap();
        assert_eq!(read_log(&gz).unwrap(), "hello");
        assert!(read_instance(&g.join("nope"), None, ClassMap::empty()).is_err());
    }

    #[test]
    fn finds_shared_logs() {
        let t = "[latest.log](<https://mclo.gs/aB3dE9>) and https://api.mclo.gs/1/raw/x https://mclo.gs/aB3dE9 mclo.gs/Qwer12!";
        assert_eq!(shared_logs(t), ["aB3dE9", "Qwer12"]);
    }

    #[test]
    fn fabric_missing_dependency() {
        let log = "[main/INFO]: Loading Minecraft 1.21.1 with Fabric Loader 0.16.9\n\
            net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!\n\
            A potential solution has been determined, this may resolve your problem:\n\
            \t - Install fabric-api, any version.\n\
            More details:\n\
            \t - Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of mod 'Fabric API' (fabric-api), which is missing!\n";
        let a = analyze_text(log, &ClassMap::empty());
        assert_eq!(a.minecraft.as_deref(), Some("1.21.1"));
        assert!(a.findings.iter().any(|f| f.code == "missing-dependency"));
        assert!(a.findings.iter().any(|f| f.code == "loader-suggestion"));
        assert_eq!(a.suspects[0].name, "Sodium Extra");
    }

    #[test]
    fn forge_missing_dependency() {
        let log = "Missing or unsupported mandatory dependencies:\n\
            \tMod ID: 'geckolib', Requested by: 'alexsmobs', Expected range: '[4.4,)', Actual version: '[MISSING]'\n";
        let a = analyze_text(log, &ClassMap::empty());
        assert!(
            a.findings
                .iter()
                .any(|f| f.code == "missing-dependency" && f.title.contains("geckolib"))
        );
    }

    #[test]
    fn stack_trace_blame() {
        let log = "---- Minecraft Crash Report ----\nDescription: Ticking entity\n\n\
            java.lang.NullPointerException: Cannot invoke \"Object.toString()\"\n\
            \tat com.example.coolmod.entity.Thing.tick(Thing.java:42)\n\
            \tat net.minecraft.class_1297.handler$zza000$lithium$onTick(class_1297.java:9)\n\
            \tat net.minecraft.server.MinecraftServer.tick(MinecraftServer.java:1)\n\n\
            Minecraft Version: 1.21.1\n";
        let a = analyze_text(log, &ClassMap::empty());
        assert_eq!(a.kind, "crash report");
        assert_eq!(a.description.as_deref(), Some("Ticking entity"));
        let names: Vec<&str> = a.suspects.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"coolmod"), "{names:?}");
        assert!(names.contains(&"lithium"), "{names:?}");
    }

    #[test]
    fn mixin_and_java() {
        let log = "org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: An unexpected critical error was encountered\n\
            Caused by: org.spongepowered.asm.mixin.injection.throwables.InvalidInjectionException: Critical injection failure: @Inject annotation on render could not find any targets matching 'x' in net.minecraft.class_1 [PREINJECT Applicator Phase -> fancymod.mixins.json:WorldRendererMixin from mod fancymod -> Prepare Injections]\n\
            java.lang.UnsupportedClassVersionError: x has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0\n";
        let a = analyze_text(log, &ClassMap::empty());
        assert!(
            a.findings
                .iter()
                .any(|f| f.code == "mixin" && f.title.contains("fancymod"))
        );
        let j = a
            .findings
            .iter()
            .find(|f| f.code == "java-version")
            .unwrap();
        assert!(j.hint.as_deref().unwrap().contains("21"));
    }

    #[test]
    fn package_guess() {
        assert_eq!(
            guess_from_package("me.jellysquid.mods.sodium.client"),
            "sodium"
        );
        assert_eq!(guess_from_package("com.simibubi.create.content"), "create");
        assert_eq!(mixin_config_mod("sodium.mixins.json"), "sodium");
        assert_eq!(mixin_config_mod("mixins.create.json"), "create");
    }
}
