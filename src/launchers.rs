//! Finds modpacks that launchers have installed on this computer, and the
//! logs that belong to them. Only reads folder names, small instance files
//! and the first lines of logs. Launcher databases and account files are
//! never opened, because they hold sign-in tokens. Of a launcher's own
//! settings only the line with the instance folder is kept, and of
//! launcher_profiles.json only profile names, folders and versions.

use crate::model::Loader;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Instance {
    pub launcher: String,
    pub name: String,
    /// The folder to open as a pack.
    pub dir: PathBuf,
    /// Where mods/, logs/ and crash-reports/ are.
    pub game: PathBuf,
    pub minecraft: Option<String>,
    pub loader: Option<Loader>,
    /// Jars in mods/.
    pub mods: usize,
    /// Seconds since 1970, from the newest log.
    pub last_played: Option<u64>,
}

/// A folder whose subfolders are instances.
#[derive(Debug, Clone, PartialEq)]
struct Root {
    launcher: &'static str,
    dir: PathBuf,
}

/// Every place the known launchers keep instances by default.
fn roots() -> Vec<Root> {
    let mut out = Vec::new();
    // Collecting the parts gives one kind of slash on Windows.
    let mut add = |launcher, dir: PathBuf| {
        out.push(Root {
            launcher,
            dir: dir.components().collect(),
        })
    };
    let Some(b) = directories::BaseDirs::new() else {
        return out;
    };
    let home = b.home_dir().to_path_buf();
    // %APPDATA%, ~/.local/share, ~/Library/Application Support
    let mut data = vec![b.data_dir().to_path_buf()];
    if cfg!(target_os = "macos") || cfg!(windows) {
        data.push(b.data_local_dir().to_path_buf());
    } else {
        data.push(b.config_dir().to_path_buf());
    }
    let flatpak = |id: &str| home.join(".var/app").join(id).join("data");
    let mut both = data.clone();
    if cfg!(target_os = "linux") {
        for id in [
            "com.modrinth.ModrinthApp",
            "org.prismlauncher.PrismLauncher",
            "org.polymc.PolyMC",
            "com.atlauncher.ATLauncher",
            "io.gdevs.GDLauncher",
        ] {
            both.push(flatpak(id));
        }
    }
    for d in &both {
        add("Modrinth", d.join("ModrinthApp/profiles"));
        add("Modrinth", d.join("com.modrinth.theseus/profiles"));
        for (name, folder, cfg) in [
            ("Prism", "PrismLauncher", "prismlauncher.cfg"),
            ("PolyMC", "PolyMC", "polymc.cfg"),
            ("MultiMC", "MultiMC", "multimc.cfg"),
            ("MultiMC", "multimc", "multimc.cfg"),
        ] {
            let base = d.join(folder);
            add(name, instance_dir(&base, cfg));
        }
        add("ATLauncher", d.join("ATLauncher/instances"));
        add("ATLauncher", d.join("atlauncher/instances"));
        add("GDLauncher", d.join("gdlauncher_next/instances"));
        add("GDLauncher", d.join("gdlauncher_carbon/data/instances"));
        add("FTB App", d.join(".ftba/instances"));
        add("Technic", d.join(".technic/modpacks"));
    }
    add("FTB App", home.join(".ftba/instances"));
    add("Technic", home.join(".technic/modpacks"));
    let docs = directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf));
    for d in [Some(home.clone()), docs].into_iter().flatten() {
        add("CurseForge", d.join("curseforge/minecraft/Instances"));
        add("CurseForge", d.join("Curse/Minecraft/Instances"));
        add("CurseForge", d.join("Twitch/Minecraft/Instances"));
    }
    out
}

/// Prism and friends can keep instances elsewhere; their settings say where.
fn instance_dir(base: &Path, cfg: &str) -> PathBuf {
    use std::io::BufRead;
    let set = std::fs::File::open(base.join(cfg))
        .ok()
        .and_then(|f| {
            std::io::BufReader::new(f)
                .lines()
                .map_while(|l| l.ok())
                .find_map(|l| ini(&l, "InstanceDir"))
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "instances".into());
    base.join(set)
}

fn ini(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').replace("\\\\", "\\"))
    })
}

/// The vanilla launcher's folder.
fn vanilla_dir() -> Option<PathBuf> {
    let b = directories::BaseDirs::new()?;
    Some(if cfg!(target_os = "macos") {
        b.data_dir().join("minecraft")
    } else if cfg!(windows) {
        b.data_dir().join(".minecraft")
    } else {
        b.home_dir().join(".minecraft")
    })
}

/// Everything installed, most recently played first. `extra` are folders the
/// user pointed at: an instance, or a folder full of them.
pub fn find(extra: &[PathBuf]) -> Vec<Instance> {
    let mut list = Vec::new();
    // For README pictures: only the demo folders, not this computer's packs.
    #[cfg(feature = "drive")]
    if std::env::var_os("PACKBUN_ONLY_EXTRA").is_some() {
        extra.iter().for_each(|e| scan_extra(e, &mut list));
        return tidy(list);
    }
    for r in roots() {
        scan_root(&r.dir, r.launcher, &mut list);
    }
    if let Some(d) = vanilla_dir() {
        vanilla(&d, &mut list);
    }
    for e in extra {
        scan_extra(e, &mut list);
    }
    tidy(list)
}

/// A folder the user pointed at: an instance, a folder full of them, or a
/// launcher's own folder with the instances further down.
fn scan_extra(dir: &Path, out: &mut Vec<Instance>) {
    let before = out.len();
    for sub in [
        "instances",
        "Instances",
        "profiles",
        "minecraft/Instances",
        "data/instances",
    ] {
        scan_root(&dir.join(sub), "Own folder", out);
    }
    if out.len() > before {
        return;
    }
    if looks_like_instance(dir) {
        out.extend(read_instance(dir, "Own folder"));
    } else {
        scan_root(dir, "Own folder", out);
    }
}

/// Drops the same folder found twice and sorts.
fn tidy(list: Vec<Instance>) -> Vec<Instance> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<Instance> = list
        .into_iter()
        .filter(|i| seen.insert(i.game.canonicalize().unwrap_or_else(|_| i.game.clone())))
        .collect();
    out.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

fn scan_root(dir: &Path, launcher: &str, out: &mut Vec<Instance>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        // Launchers keep things like .LAUNCHER_TEMP and _MMC_TEMP in there.
        let name = e.file_name().to_string_lossy().into_owned();
        if !p.is_dir() || name.starts_with('.') || name.starts_with('_') {
            continue;
        }
        out.extend(read_instance(&p, launcher));
    }
}

/// The folder with mods/ and logs/ in it.
pub fn game_dir(dir: &Path) -> PathBuf {
    let inner = dir.join("instance");
    // GDLauncher keeps the game one level down, next to instance.json.
    if dir.join("instance.json").is_file() && inner.is_dir() {
        return inner;
    }
    crate::pack::folder::game_root(dir)
}

fn looks_like_instance(dir: &Path) -> bool {
    let g = game_dir(dir);
    ["mods", "options.txt", "logs/latest.log"]
        .iter()
        .any(|s| g.join(s).exists())
        || dir.join("mmc-pack.json").is_file()
        || dir.join("minecraftinstance.json").is_file()
}

fn read_json(p: &Path) -> Option<Value> {
    // Instance files are small; a huge one isn't what we're looking for.
    if std::fs::metadata(p).ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

fn read_instance(dir: &Path, launcher: &str) -> Option<Instance> {
    if !looks_like_instance(dir) {
        return None;
    }
    let game = game_dir(dir);
    let mut i = Instance {
        launcher: launcher.to_string(),
        name: dir.file_name()?.to_string_lossy().into_owned(),
        // GDLauncher: the inner folder is what can be read as a pack.
        dir: if game.file_name().is_some_and(|n| n == "instance") {
            game.clone()
        } else {
            dir.to_path_buf()
        },
        minecraft: None,
        loader: None,
        mods: std::fs::read_dir(game.join("mods"))
            .map(|d| {
                d.flatten()
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"))
                    .count()
            })
            .unwrap_or(0),
        last_played: newest_log_time(&game),
        game,
    };
    // Prism, PolyMC, MultiMC.
    if let Ok(t) = std::fs::read_to_string(dir.join("instance.cfg"))
        && let Some(n) = ini(&t, "name").filter(|n| !n.is_empty())
    {
        i.name = n;
    }
    if let Some(v) = read_json(&dir.join("mmc-pack.json")) {
        for c in v["components"].as_array().into_iter().flatten() {
            match c["uid"].as_str().unwrap_or("") {
                "net.minecraft" => i.minecraft = text(&c["version"]),
                "net.fabricmc.fabric-loader" => i.loader = Some(Loader::Fabric),
                "org.quiltmc.quilt-loader" => i.loader = Some(Loader::Quilt),
                "net.minecraftforge" => i.loader = Some(Loader::Forge),
                "net.neoforged" => i.loader = Some(Loader::NeoForge),
                _ => {}
            }
        }
    }
    // CurseForge app.
    if let Some(v) = read_json(&dir.join("minecraftinstance.json")) {
        i.name = text(&v["name"]).unwrap_or(i.name);
        i.minecraft = text(&v["gameVersion"]).or(i.minecraft);
        i.loader = v["baseModLoader"]["name"]
            .as_str()
            .and_then(loader_in)
            .or(i.loader);
    }
    // ATLauncher, FTB App, GDLauncher all call it instance.json.
    if let Some(v) = read_json(&dir.join("instance.json")) {
        let l = &v["launcher"];
        i.name = text(&l["name"]).or(text(&v["name"])).unwrap_or(i.name);
        i.minecraft = text(&v["mcVersion"])
            .or(text(&v["game_configuration"]["version"]["release"]))
            .or(l.is_object().then(|| text(&v["id"])).flatten())
            .or(i.minecraft);
        let gd = &v["game_configuration"]["version"]["modloaders"][0]["type"];
        i.loader = [&l["loaderVersion"]["type"], &v["modLoader"], gd]
            .into_iter()
            .filter_map(|x| x.as_str())
            .find_map(loader_in)
            .or(i.loader);
    }
    // Modrinth keeps this in its database; the last log says it too.
    if i.minecraft.is_none() || i.loader.is_none() {
        let (mc, l) = from_log(&i.game.join("logs/latest.log"));
        i.minecraft = i.minecraft.or(mc);
        i.loader = i.loader.or(l);
    }
    Some(i)
}

fn loader_in(s: &str) -> Option<Loader> {
    let s = s.to_ascii_lowercase();
    // "neoforge" contains "forge", so the order matters.
    [
        ("neoforge", Loader::NeoForge),
        ("fabric", Loader::Fabric),
        ("quilt", Loader::Quilt),
        ("forge", Loader::Forge),
    ]
    .into_iter()
    .find(|(n, _)| s.contains(n))
    .map(|(_, l)| l)
}

/// Minecraft version and loader from the first lines of a log.
pub fn from_log(p: &Path) -> (Option<String>, Option<Loader>) {
    let mut head = Vec::new();
    if let Ok(f) = std::fs::File::open(p) {
        let _ = f.take(16 * 1024).read_to_end(&mut head);
    }
    platform_in(&String::from_utf8_lossy(&head))
}

fn platform_in(head: &str) -> (Option<String>, Option<Loader>) {
    for l in head.lines() {
        if let Some((_, rest)) = l.split_once("Loading Minecraft ")
            && let Some((mc, loader)) = rest.split_once(" with ")
        {
            return (Some(mc.trim().to_string()), loader_in(loader));
        }
        if let Some((_, rest)) = l.split_once("--fml.mcVersion, ") {
            let mc = rest.split([',', ']']).next().map(|s| s.trim().to_string());
            let neo = l.contains("--fml.neoForgeVersion");
            let loader = if neo { Loader::NeoForge } else { Loader::Forge };
            return (mc, Some(loader));
        }
    }
    (None, None)
}

/// The vanilla launcher: its own folder, and profiles with their own folder.
fn vanilla(dir: &Path, out: &mut Vec<Instance>) {
    let has_mods = std::fs::read_dir(dir.join("mods")).is_ok_and(|mut d| d.next().is_some());
    if has_mods || dir.join("logs/latest.log").is_file() {
        out.extend(read_instance(dir, "Minecraft Launcher").map(|i| Instance {
            name: ".minecraft".into(),
            ..i
        }));
    }
    /// Only these fields are kept; older launchers had tokens in this file.
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct File {
        profiles: std::collections::BTreeMap<String, Profile>,
    }
    #[derive(serde::Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct Profile {
        name: Option<String>,
        game_dir: Option<PathBuf>,
        last_version_id: Option<String>,
    }
    let file: File = std::fs::File::open(dir.join("launcher_profiles.json"))
        .ok()
        .and_then(|f| serde_json::from_reader(std::io::BufReader::new(f)).ok())
        .unwrap_or_default();
    for p in file.profiles.into_values() {
        let Some(g) = p.game_dir.filter(|g| g.is_dir()) else {
            continue;
        };
        if let Some(mut i) = read_instance(&g, "Minecraft Launcher") {
            i.name = p.name.filter(|n| !n.is_empty()).unwrap_or(i.name);
            i.loader = p
                .last_version_id
                .as_deref()
                .and_then(loader_in)
                .or(i.loader);
            out.push(i);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogKind {
    /// crash-reports/*.txt
    CrashReport,
    /// hs_err_pid*.log, written by Java itself
    JavaCrash,
    /// logs/latest.log
    Latest,
    Debug,
    /// What the game printed as errors; Crash Assistant and some launchers save it.
    Stderr,
    Launcher,
    /// Crash Assistant's own log.
    CrashAssistant,
    Older,
}

impl LogKind {
    pub fn label(self) -> &'static str {
        match self {
            LogKind::CrashReport => "crash report",
            LogKind::JavaCrash => "Java crash file",
            LogKind::Latest => "latest log",
            LogKind::Debug => "debug log",
            LogKind::Stderr => "error output",
            LogKind::Launcher => "launcher log",
            LogKind::CrashAssistant => "Crash Assistant's own log",
            LogKind::Older => "older log",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LogFile {
    pub path: PathBuf,
    pub kind: LogKind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
}

fn modified(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn newest_log_time(game: &Path) -> Option<u64> {
    std::fs::metadata(game.join("logs/latest.log"))
        .ok()
        .map(|m| modified(&m))
}

/// Logs and crash reports of a game folder, newest first.
pub fn logs(game: &Path) -> Vec<LogFile> {
    let mut out = Vec::new();
    let mut take = |dir: PathBuf, pick: &dyn Fn(&str) -> Option<LogKind>| {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            let Ok(m) = e.metadata() else { continue };
            if !m.is_file() || m.len() == 0 {
                continue;
            }
            if let Some(kind) = pick(&name) {
                out.push(LogFile {
                    path: e.path(),
                    kind,
                    size: m.len(),
                    modified: modified(&m),
                });
            }
        }
    };
    let java = |n: &str| {
        (n.starts_with("hs_err_pid") && n.ends_with(".log")).then_some(LogKind::JavaCrash)
    };
    take(game.join("crash-reports"), &|n| {
        n.ends_with(".txt").then_some(LogKind::CrashReport)
    });
    take(game.to_path_buf(), &java);
    take(game.join("logs"), &|n| {
        java(n).or(match n {
            "latest.log" => Some(LogKind::Latest),
            "debug.log" => Some(LogKind::Debug),
            "stderr_stream.log" | "latest_stderr.log" => Some(LogKind::Stderr),
            "launcher_log.txt" | "stdout-logs.txt" => Some(LogKind::Launcher),
            _ if n.ends_with(".log.gz") => Some(LogKind::Older),
            _ => None,
        })
    });
    take(game.join("logs").join("crash_assistant"), &|n| {
        (n == "crash_assistant_app.log").then_some(LogKind::CrashAssistant)
    });
    // Files of one session are written within minutes; among those the kind decides.
    out.sort_by_key(|l| {
        (
            std::cmp::Reverse(l.modified / 900),
            l.kind as u8,
            std::cmp::Reverse(l.modified),
        )
    });
    out
}

/// The game folder a log file belongs to, if it's in one.
pub fn game_of_log(log: &Path) -> Option<PathBuf> {
    let mut d = log.parent()?;
    while matches!(
        d.file_name().and_then(|n| n.to_str()),
        Some("crash_assistant" | "logs" | "crash-reports")
    ) {
        d = d.parent()?;
    }
    let ok = d.join("mods").is_dir() && logs(d).iter().any(|l| l.path == log);
    ok.then(|| d.to_path_buf())
}

/// Seconds since midnight from a line like `[23:15:39] [main/INFO]...` or
/// `[01Dec2026 23:15:39.123]`.
fn clock(line: &str) -> Option<u64> {
    let t = line.strip_prefix('[')?.split(']').next()?;
    let t = t.rsplit(' ').next()?;
    let mut it = t.split(':');
    let (h, m) = (
        it.next()?.parse::<u64>().ok()?,
        it.next()?.parse::<u64>().ok()?,
    );
    let s = it.next()?.split('.').next()?.parse::<u64>().ok()?;
    (h < 24 && m < 60 && s < 61).then_some(h * 3600 + m * 60 + s)
}

/// When the session that wrote latest.log began: its last write minus the time
/// between its first and last line. Doesn't depend on the time zone.
pub fn session_start(logs: &[LogFile]) -> Option<u64> {
    let l = logs.iter().find(|l| l.kind == LogKind::Latest)?;
    let text = crate::cmd::crash::ends_of(&l.path, 16 * 1024, 64 * 1024).ok()?;
    let first = text.lines().find_map(clock)?;
    let last = text.lines().rev().find_map(clock)?;
    Some(l.modified.saturating_sub((last + 86_400 - first) % 86_400))
}

/// The log to read first: a crash report or Java crash file from the last
/// session, otherwise latest.log.
pub fn best_log(logs: &[LogFile]) -> Option<&LogFile> {
    pick_log(logs, session_start(logs))
}

fn pick_log(logs: &[LogFile], started: Option<u64>) -> Option<&LogFile> {
    let latest = logs.iter().find(|l| l.kind == LogKind::Latest);
    // Reports are written at the end of a session. Without a readable start,
    // only one written together with the log counts.
    let since = started.or(latest.map(|l| l.modified.saturating_sub(60)));
    logs.iter()
        .filter(|l| matches!(l.kind, LogKind::CrashReport | LogKind::JavaCrash))
        .filter(|l| since.is_none_or(|t| l.modified >= t))
        .max_by_key(|l| l.modified)
        .or(latest)
        .or(logs.first())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn reads_every_launchers_files() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        put(&r.join("a/instance.cfg"), "[General]\nname=My Prism pack\n");
        put(
            &r.join("a/mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.21.1"},{"uid":"net.neoforged","version":"21.1.77"}]}"#,
        );
        put(&r.join("a/.minecraft/mods/x.jar"), "x");
        put(
            &r.join("b/minecraftinstance.json"),
            r#"{"name":"CF pack","gameVersion":"1.20.1","baseModLoader":{"name":"forge-47.2.0"}}"#,
        );
        put(
            &r.join("c/instance.json"),
            r#"{"id":"1.19.2","launcher":{"name":"AT pack","loaderVersion":{"type":"Fabric"}}}"#,
        );
        put(&r.join("c/mods/x.jar"), "x");
        put(
            &r.join("e/logs/latest.log"),
            "[1:1] [main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1\n",
        );
        put(
            &r.join("g/instance.json"),
            r#"{"name":"GD pack","game_configuration":{"version":{"release":"1.21","modloaders":[{"type":"Quilt"}]}}}"#,
        );
        put(&r.join("g/instance/mods/x.jar"), "x");
        put(&r.join("_MMC_TEMP/mods/x.jar"), "x");
        put(&r.join("nothing/readme.txt"), "x");
        let mut v = Vec::new();
        scan_root(r, "T", &mut v);
        let get = |n: &str| {
            v.iter()
                .find(|i| i.name == n)
                .unwrap_or_else(|| panic!("{n}"))
        };
        let check = |n: &str, mc: &str, l: Loader| {
            let i = get(n);
            assert_eq!(i.minecraft.as_deref(), Some(mc), "{n}");
            assert_eq!(i.loader, Some(l), "{n}");
        };
        assert_eq!(v.len(), 5);
        check("My Prism pack", "1.21.1", Loader::NeoForge);
        assert_eq!(get("My Prism pack").mods, 1);
        check("CF pack", "1.20.1", Loader::Forge);
        check("AT pack", "1.19.2", Loader::Fabric);
        check("e", "26.3", Loader::Fabric);
        check("GD pack", "1.21", Loader::Quilt);
        assert!(get("GD pack").dir.ends_with("g/instance"));
    }

    #[test]
    fn forge_logs_name_the_version() {
        let l = "[main/INFO]: ModLauncher running: args [--fml.neoForgeVersion, 21.1.77, --fml.mcVersion, 1.21.1, --x]";
        assert_eq!(
            platform_in(l),
            (Some("1.21.1".into()), Some(Loader::NeoForge))
        );
    }

    #[test]
    fn picks_the_log_of_the_last_session() {
        let f = |kind, modified| LogFile {
            path: PathBuf::new(),
            kind,
            size: 1,
            modified,
        };
        let old = [f(LogKind::Latest, 10_000), f(LogKind::CrashReport, 100)];
        assert_eq!(pick_log(&old, None).unwrap().kind, LogKind::Latest);
        let new = [f(LogKind::Latest, 10_000), f(LogKind::CrashReport, 9_990)];
        assert_eq!(pick_log(&new, None).unwrap().kind, LogKind::CrashReport);
        // Crashed, started again, played fine: the crash is the earlier session.
        let two = [f(LogKind::Latest, 10_000), f(LogKind::CrashReport, 9_600)];
        assert_eq!(pick_log(&two, Some(9_700)).unwrap().kind, LogKind::Latest);
        assert_eq!(clock("[23:15:39] [main/INFO]: x"), Some(83_739));
        assert_eq!(clock("[01Dec2026 00:00:01.123] [main/INFO]"), Some(1));
        assert_eq!(clock("at foo"), None);
        assert!(best_log(&[]).is_none());
    }

    #[test]
    fn finds_logs() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        put(&g.join("logs/latest.log"), "x");
        put(&g.join("logs/stderr_stream.log"), "x");
        put(&g.join("logs/rei.log"), "x");
        put(&g.join("logs/crash_assistant/crash_assistant_app.log"), "x");
        put(&g.join("crash-reports/crash-1.txt"), "x");
        put(&g.join("hs_err_pid12.log"), "x");
        assert_eq!(logs(g).len(), 5);
    }
}
