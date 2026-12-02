use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::launch::Gc;
use crate::model::{Kind, Loader, OverrideSide, Pack, SideSupport};
use crate::report::{self, dim};
use crate::{Global, Side};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::path::{Path, PathBuf};

pub fn install(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    out: &Path,
    side: Side,
    prism: bool,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let side = match side {
        Side::Client => OverrideSide::Client,
        Side::Server => OverrideSide::Server,
    };
    prepare_side(ctx, &mut pack, side);
    super::print_pack_header("install", &pack);
    check_target(out)?;
    let notes = write_install(ctx, &pack, out, side, prism)?;
    for n in notes {
        println!("  {} {n}", dim("note:"));
    }
    if prism {
        println!("Wrote a Prism Launcher instance to {}", out.display());
        println!(
            "{}",
            dim(
                "Move the folder into Prism's instances folder (or use Add Instance > Import) and it shows up."
            )
        );
    } else {
        println!("Installed to {}", out.display());
        println!(
            "{}",
            dim(&format!(
                "Point a launcher profile at this folder and pick {} for Minecraft {}.",
                pack.loader, pack.minecraft
            ))
        );
    }
    report::print_notes(&ctx.take_notes());
    Ok(0)
}

/// Finds out which files this side needs.
pub fn prepare_side(ctx: &Ctx, pack: &mut Pack, side: OverrideSide) {
    if side == OverrideSide::Server {
        let a = analyze(ctx, pack, &Want::lookups());
        for i in 0..pack.entries.len() {
            if a.client_only(pack, i) {
                pack.entries[i].env.server = SideSupport::Unsupported;
            }
        }
    } else {
        crate::analyze::resolve_curseforge(ctx, pack);
    }
}

/// Downloads everything into `out`, as a plain game folder or a Prism instance.
pub fn write_install(
    ctx: &Ctx,
    pack: &Pack,
    out: &Path,
    side: OverrideSide,
    prism: bool,
) -> Result<Vec<String>> {
    let game = if prism {
        out.join(".minecraft")
    } else {
        out.to_path_buf()
    };
    let notes = download_into(ctx, pack, &game, side, "file(s)")?;
    if prism {
        write_prism(pack, out)?;
    }
    Ok(notes)
}

/// Writes an instance as a new folder next to the old one: mods, packs and
/// configs, not worlds, logs or screenshots. Prism and MultiMC settings come along.
pub fn copy_instance(ctx: &Ctx, pack: &Pack, out: &Path) -> Result<Vec<String>> {
    let origin = pack
        .origin
        .as_ref()
        .context("pack has no source folder to copy")?;
    let root = crate::pack::folder::game_root(origin);
    let game = match root.strip_prefix(origin) {
        Ok(inner) => out.join(inner),
        Err(_) => out.to_path_buf(),
    };
    let notes = download_into(ctx, pack, &game, OverrideSide::Both, "file(s)")?;
    std::fs::create_dir_all(game.join("mods"))?;
    // What the pack model leaves out of mods/: subfolders some loaders use.
    for e in std::fs::read_dir(root.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            copy_tree(ctx, &e.path(), &game.join("mods").join(e.file_name()))?;
        }
    }
    if origin.join("mmc-pack.json").is_file() {
        std::fs::copy(origin.join("mmc-pack.json"), out.join("mmc-pack.json"))?;
        if origin.join("patches").is_dir() {
            copy_tree(ctx, &origin.join("patches"), &out.join("patches"))?;
        }
        if let Ok(t) = std::fs::read_to_string(origin.join("instance.cfg")) {
            let t: String = t
                .lines()
                .map(|l| match l.strip_prefix("name=") {
                    Some(n) => format!("name={n} (copy)\n"),
                    None => format!("{l}\n"),
                })
                .collect();
            crate::net::write_atomic(&out.join("instance.cfg"), t.as_bytes())?;
        }
    } else if !pack.loader_version.is_empty() {
        // Without a loader version Prism couldn't use the files anyway.
        write_prism(pack, out)?;
    }
    Ok(notes)
}

fn copy_tree(ctx: &Ctx, from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        ctx.net.check_cancel()?;
        let Ok(t) = e.file_type() else { continue };
        let dest = to.join(e.file_name());
        if t.is_dir() {
            copy_tree(ctx, &e.path(), &dest)?;
        } else if t.is_file() {
            std::fs::copy(e.path(), &dest)
                .with_context(|| format!("can't copy {}", e.path().display()))?;
        }
    }
    Ok(())
}

fn download_into(
    ctx: &Ctx,
    pack: &Pack,
    dir: &Path,
    side: OverrideSide,
    what: &str,
) -> Result<Vec<String>> {
    ctx.net.monitor.status(&format!(
        "downloading and writing {} {what}...",
        pack.entries.len()
    ));
    let total = pack.entries.len() + pack.overrides.len();
    let progress = ctx.net.monitor.count("writing files", total);
    let fetch = |e: &crate::model::Entry| ctx.fetch(e);
    let step = || {
        progress.tick();
        ctx.net.check_cancel()
    };
    crate::pack::folder::write_steps(pack, dir, Some(side), &fetch, &step)
}

fn check_target(out: &Path) -> Result<()> {
    if out.is_file() {
        bail!(
            "{} is a file; give a folder to install into.",
            out.display()
        );
    }
    if out.is_dir()
        && std::fs::read_dir(out)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
    {
        eprintln!(
            "note: {} isn't empty; files from the pack overwrite files with the same name.",
            out.display()
        );
    }
    Ok(())
}

pub fn prism_components(pack: &Pack) -> serde_json::Value {
    let mut c =
        vec![json!({ "uid": "net.minecraft", "version": pack.minecraft, "important": true })];
    match pack.loader {
        Loader::Fabric => {
            c.push(json!({ "uid": "net.fabricmc.intermediary", "version": pack.minecraft, "dependencyOnly": true }));
            c.push(json!({ "uid": "net.fabricmc.fabric-loader", "version": pack.loader_version }));
        }
        Loader::Quilt => {
            c.push(json!({ "uid": "net.fabricmc.intermediary", "version": pack.minecraft, "dependencyOnly": true }));
            c.push(json!({ "uid": "org.quiltmc.quilt-loader", "version": pack.loader_version }));
        }
        Loader::Forge => {
            c.push(json!({ "uid": "net.minecraftforge", "version": pack.loader_version }))
        }
        Loader::NeoForge => {
            c.push(json!({ "uid": "net.neoforged", "version": pack.loader_version }))
        }
        Loader::Vanilla => {}
    }
    json!({ "components": c, "formatVersion": 1 })
}

fn write_prism(pack: &Pack, out: &Path) -> Result<()> {
    let mmc = prism_components(pack);
    crate::net::write_atomic(
        &out.join("mmc-pack.json"),
        serde_json::to_string_pretty(&mmc)?.as_bytes(),
    )?;
    let mods = pack.mods().count();
    let mem = super::optimize::memory_for(mods, pack.count(Kind::ShaderPack) > 0);
    let name = if pack.name.is_empty() {
        "Modpack"
    } else {
        &pack.name
    };
    let cfg = format!(
        "InstanceType=OneSix\nname={name}\nOverrideMemory=true\nMaxMemAlloc={}\nMinMemAlloc=1024\n",
        mem * 1024
    );
    crate::net::write_atomic(&out.join("instance.cfg"), cfg.as_bytes())?;
    Ok(())
}

pub fn server_pack(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    out: &Path,
    no_loader: bool,
    memory: Option<&str>,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let a = analyze(
        ctx,
        &mut pack,
        &Want {
            jars: Jars::Cached,
            modrinth: true,
            curseforge: true,
        },
    );
    super::print_pack_header("server-pack", &pack);
    let zip_out = is_zip(out);
    if !zip_out {
        check_target(out)?;
    }
    let r = build_server(ctx, &pack, &a, out, no_loader, memory, None)?;
    if let Some(e) = &r.loader_error {
        println!(
            "  {} couldn't get the loader: {e}",
            report::paint("33;1", "[warn ]")
        );
    }
    println!();
    println!("  {} mods and {} config files", r.mods, r.configs);
    if !r.left_out.is_empty() {
        println!(
            "  left out {} client-only mod(s): {}",
            r.left_out.len(),
            report::clip(&r.left_out.join(", "), 300)
        );
    }
    println!(
        "  Java {}, {} GB heap in the start scripts",
        r.java, r.memory
    );
    println!();
    println!("Wrote {}", out.display());
    println!(
        "{}",
        dim(
            "Before the first start, read https://aka.ms/MinecraftEULA and set eula=true in eula.txt. README-server.txt has the details."
        )
    );
    report::print_notes(&ctx.take_notes());
    Ok(0)
}

pub struct ServerReport {
    pub mods: usize,
    pub configs: usize,
    pub left_out: Vec<String>,
    pub java: u32,
    /// Heap size in GB, as written in the scripts.
    pub memory: String,
    pub loader_error: Option<String>,
}

pub fn is_zip(out: &Path) -> bool {
    out.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Splits a pack into what a server needs and the names of what it doesn't.
pub fn server_side(pack: &Pack, a: &Analysis) -> (Pack, Vec<String>) {
    let mut left_out = Vec::new();
    let mut keep = Vec::new();
    for (i, e) in pack.entries.iter().enumerate() {
        if e.is_disabled() || matches!(e.kind, Kind::ResourcePack | Kind::ShaderPack) {
            continue;
        }
        if e.env.server == SideSupport::Unsupported || a.client_only(pack, i) {
            left_out.push(a.name(pack, i));
            continue;
        }
        keep.push(e.clone());
    }
    let mut server = pack.clone();
    server.entries = keep;
    left_out.sort_by_key(|s| s.to_ascii_lowercase());
    (server, left_out)
}

/// Builds the server folder or zip: files, start scripts and the loader.
pub fn build_server(
    ctx: &Ctx,
    pack: &Pack,
    a: &Analysis,
    out: &Path,
    no_loader: bool,
    memory: Option<&str>,
    gc: Option<Gc>,
) -> Result<ServerReport> {
    let (server, left_out) = server_side(pack, a);
    let zip_out = is_zip(out);
    let dir: PathBuf = if zip_out {
        let d = out.with_extension("building");
        if d.exists() {
            std::fs::remove_dir_all(&d)
                .with_context(|| format!("can't clear the old staging folder {}", d.display()))?;
        }
        d
    } else {
        out.to_path_buf()
    };
    let r = fill_server(ctx, &server, left_out, &dir, no_loader, memory, gc).and_then(|r| {
        if zip_out {
            ctx.net.monitor.hint("packing the zip");
            ctx.net.check_cancel()?;
            zip_dir(&dir, out)?;
        }
        Ok(r)
    });
    if zip_out {
        std::fs::remove_dir_all(&dir).ok();
    }
    r
}

fn fill_server(
    ctx: &Ctx,
    server: &Pack,
    left_out: Vec<String>,
    dir: &Path,
    no_loader: bool,
    memory: Option<&str>,
    gc: Option<Gc>,
) -> Result<ServerReport> {
    download_into(ctx, server, dir, OverrideSide::Server, "server file(s)")?;
    let mods = server.mods().count();
    let mem = memory
        .map(|m| m.trim_end_matches(['G', 'g']).to_string())
        .unwrap_or_else(|| super::optimize::memory_for(mods, false).to_string());
    let java = super::optimize::java_for(&server.minecraft);
    // The flags only depend on roughly how much memory there is.
    let gb = mem.parse::<u32>().unwrap_or(8);
    let gc = gc.unwrap_or_else(|| crate::launch::best_gc(java, gb));
    let start = crate::launch::server(server, gb, gc);
    let mut loader_error = None;
    ctx.net.monitor.hint("getting the loader");
    let launch = if no_loader {
        None
    } else {
        match fetch_loader(ctx, server, dir) {
            Ok(l) => Some(l),
            Err(e) if crate::net::is_cancelled(&e) => return Err(e),
            Err(e) => {
                loader_error = Some(format!("{e:#}"));
                None
            }
        }
    };
    write_scripts(dir, server, launch.as_ref(), &mem, &start)?;
    Ok(ServerReport {
        mods,
        configs: server
            .overrides
            .iter()
            .filter(|o| o.side != OverrideSide::Client)
            .count(),
        left_out,
        java,
        memory: mem,
        loader_error,
    })
}

enum Launch {
    /// `java -jar <file>`
    Jar(String),
    /// Forge/NeoForge: run the installer once, then run.sh / run.bat.
    Installer(String),
}

fn fetch_loader(ctx: &Ctx, pack: &Pack, dir: &Path) -> Result<Launch> {
    if pack.minecraft.is_empty() {
        bail!("Minecraft version unknown");
    }
    let mc = &pack.minecraft;
    let lv = &pack.loader_version;
    match pack.loader {
        Loader::Fabric => {
            let installers = ctx.net.get_json(
                "https://meta.fabricmc.net/v2/versions/installer",
                &[],
                &[],
                crate::net::DAY,
            )?;
            let inst = installers
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .find(|i| i["stable"].as_bool() == Some(true))
                        .or(a.first())
                })
                .and_then(|i| i["version"].as_str())
                .context("no Fabric installer version found")?
                .to_string();
            let lv = if lv.is_empty() {
                let l = ctx.net.get_json(
                    "https://meta.fabricmc.net/v2/versions/loader",
                    &[],
                    &[],
                    crate::net::DAY,
                )?;
                l.as_array()
                    .and_then(|a| a.iter().find(|i| i["stable"].as_bool() == Some(true)))
                    .and_then(|i| i["version"].as_str())
                    .context("no Fabric loader version found")?
                    .to_string()
            } else {
                lv.clone()
            };
            let url =
                format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{lv}/{inst}/server/jar");
            let bytes = ctx.net.download(&url, None)?;
            crate::net::write_atomic(&dir.join("fabric-server-launch.jar"), &bytes)?;
            Ok(Launch::Jar("fabric-server-launch.jar".into()))
        }
        Loader::Forge if !lv.is_empty() => {
            let url = format!(
                "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{lv}/forge-{mc}-{lv}-installer.jar"
            );
            let bytes = ctx.net.download(&url, None)?;
            crate::net::write_atomic(&dir.join("installer.jar"), &bytes)?;
            Ok(Launch::Installer("installer.jar".into()))
        }
        Loader::NeoForge if !lv.is_empty() => {
            let url = if mc == "1.20.1" {
                format!(
                    "https://maven.neoforged.net/releases/net/neoforged/forge/{mc}-{lv}/forge-{mc}-{lv}-installer.jar"
                )
            } else {
                format!(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/{lv}/neoforge-{lv}-installer.jar"
                )
            };
            let bytes = ctx.net.download(&url, None)?;
            crate::net::write_atomic(&dir.join("installer.jar"), &bytes)?;
            Ok(Launch::Installer("installer.jar".into()))
        }
        Loader::Quilt => bail!(
            "Quilt has no direct server jar download; README-server.txt says how to install it"
        ),
        _ => bail!("the pack has no loader version"),
    }
}

fn write_scripts(
    dir: &Path,
    pack: &Pack,
    launch: Option<&Launch>,
    mem: &str,
    start: &crate::launch::Launch,
) -> Result<()> {
    let jvm = format!("-Xms{mem}G -Xmx{mem}G {}", start.flags);
    let jar_name = crate::launch::server_jar(pack);
    let old_forge = pack.loader == Loader::Forge && start.args_file.is_none();
    let (sh, bat) = match launch {
        Some(Launch::Jar(jar)) => (
            format!(
                "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\nexec java {jvm} -jar {jar} nogui\n"
            ),
            format!("@echo off\r\ncd /d \"%~dp0\"\r\njava {jvm} -jar {jar} nogui\r\npause\r\n"),
        ),
        // Forge before 1.17 installs a jar instead of run scripts.
        Some(Launch::Installer(inst)) if old_forge => {
            let uni = jar_name.replace(".jar", "-universal.jar");
            (
                format!(
                    "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\njar={jar_name}\n[ -f \"$jar\" ] || jar={uni}\nif [ ! -f \"$jar\" ]; then\n  java -jar {inst} --installServer || exit 1\n  jar={jar_name}\n  [ -f \"$jar\" ] || jar={uni}\nfi\nexec java {jvm} -jar \"$jar\" nogui\n"
                ),
                format!(
                    "@echo off\r\ncd /d \"%~dp0\"\r\nif not exist {jar_name} if not exist {uni} java -jar {inst} --installServer\r\nset JAR={jar_name}\r\nif not exist %JAR% set JAR={uni}\r\njava {jvm} -jar %JAR% nogui\r\npause\r\n"
                ),
            )
        }
        Some(Launch::Installer(inst)) => {
            crate::net::write_atomic(
                &dir.join("user_jvm_args.txt"),
                format!("{jvm}\n").as_bytes(),
            )?;
            (
                format!(
                    "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\nif [ ! -f run.sh ]; then\n  java -jar {inst} --installServer || exit 1\nfi\nexec sh run.sh nogui\n"
                ),
                format!(
                    "@echo off\r\ncd /d \"%~dp0\"\r\nif not exist run.bat (\r\n  java -jar {inst} --installServer || exit /b 1\r\n)\r\ncall run.bat nogui\r\npause\r\n"
                ),
            )
        }
        None => (
            format!(
                "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\n# Put the {} server jar here first (see README-server.txt).\nexec java {jvm} -jar {jar_name} nogui\n",
                pack.loader
            ),
            format!(
                "@echo off\r\ncd /d \"%~dp0\"\r\nrem Put the {} server jar here first (see README-server.txt).\r\njava {jvm} -jar {jar_name} nogui\r\npause\r\n",
                pack.loader
            ),
        ),
    };
    crate::net::write_atomic(&dir.join("start.sh"), sh.as_bytes())?;
    crate::net::write_atomic(&dir.join("start.bat"), bat.as_bytes())?;
    let java = super::optimize::java_for(&pack.minecraft);
    let loader_help = match (pack.loader, launch) {
        (_, Some(Launch::Jar(_))) => "The Fabric server launcher is included. start.sh / start.bat runs it.".to_string(),
        (_, Some(Launch::Installer(_))) if old_forge => "The Forge installer is included. The first run of start.sh / start.bat installs the server, later runs just start it. The JVM settings are in those two files.".to_string(),
        (_, Some(Launch::Installer(_))) => "The loader installer is included. The first run of start.sh / start.bat installs the server, later runs just start it. JVM settings are in user_jvm_args.txt.".to_string(),
        (Loader::Quilt, _) => format!(
            "Download the Quilt installer from https://quiltmc.org/install/server and run:\n  java -jar quilt-installer.jar install server {} {} --install-dir=. --download-server",
            pack.minecraft, pack.loader_version
        ),
        _ => format!("Get the {} {} server for Minecraft {} from the loader's website and save it here as {jar_name}.", pack.loader, pack.loader_version, pack.minecraft),
    };
    let readme = format!(
        "Server pack for {name} {ver}\nMinecraft {mc}, {loader} {lv}, needs Java {java}.\n\n{loader_help}\n\n\
         Before the first start you have to accept the Minecraft EULA: read https://aka.ms/MinecraftEULA,\n\
         then create eula.txt containing the line eula=true.\n\n\
         Linux/macOS: sh start.sh    Windows: start.bat\n\
         Memory is set to {mem} GB in the scripts. Change -Xms/-Xmx there if the server has more or less RAM.\n\n\
         START SETTINGS\n\n{settings}\n\
         Built by {tool}. Client-only mods, resource packs and shaders were left out.\n",
        name = pack.name,
        ver = pack.version,
        mc = pack.minecraft,
        loader = pack.loader,
        lv = pack.loader_version,
        settings = crate::launch::text(start),
        tool = crate::brand::NAME,
    );
    crate::net::write_atomic(&dir.join("README-server.txt"), readme.as_bytes())?;
    Ok(())
}

fn zip_dir(dir: &Path, out: &Path) -> Result<()> {
    use std::io::Write;
    let tmp = out.with_extension("zip.part");
    let file =
        std::fs::File::create(&tmp).with_context(|| format!("can't create {}", tmp.display()))?;
    let mut w = zip::ZipWriter::new(file);
    let mut files = Vec::new();
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push(path);
                }
            }
        }
    }
    walk(dir, &mut files);
    files.sort();
    for f in files {
        let rel = f
            .strip_prefix(dir)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        let mut opts = zip::write::SimpleFileOptions::default().large_file(true);
        if rel.ends_with(".jar") || rel.ends_with(".zip") {
            opts = opts.compression_method(zip::CompressionMethod::Stored);
        }
        if rel.ends_with(".sh") {
            opts = opts.unix_permissions(0o755);
        }
        w.start_file(rel, opts)?;
        let bytes = std::fs::read(&f)?;
        w.write_all(&bytes)?;
    }
    w.finish()?;
    std::fs::rename(&tmp, out).with_context(|| format!("can't write {}", out.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Format;

    #[test]
    fn prism_components_for_fabric() {
        let mut p = Pack::new(Format::Modrinth);
        p.minecraft = "1.21.1".into();
        p.loader = Loader::Fabric;
        p.loader_version = "0.16.9".into();
        let v = prism_components(&p);
        let uids: Vec<&str> = v["components"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["uid"].as_str().unwrap())
            .collect();
        assert_eq!(
            uids,
            [
                "net.minecraft",
                "net.fabricmc.intermediary",
                "net.fabricmc.fabric-loader"
            ]
        );
    }
}
