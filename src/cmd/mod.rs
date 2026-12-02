//! One module per command. `run` dispatches.

pub mod add;
pub mod check;
pub mod convert;
pub mod crash;
pub mod diff;
pub mod info;
pub mod install;
pub mod instances;
pub mod modlist;
pub mod optimize;
pub mod recommend;
pub mod scan;
pub mod search;
pub mod serverflags;
pub mod updates;

use crate::analyze::Ctx;
use crate::model::{Format, Loader, Pack};
use crate::net::Net;
use crate::{Cli, Command, Global};
use anyhow::{Result, bail};
use std::path::Path;

pub fn run(cli: Cli) -> Result<i32> {
    let g = cli.global;
    let ctx = Ctx::new(Net::new(g.offline, g.refresh, !g.no_cache));
    match cli.cmd {
        Command::New {
            output,
            name,
            loader_version,
        } => new_pack(&ctx, &g, &output, name, loader_version),
        Command::Info {
            pack,
            list,
            names,
            json,
        } => info::run(&ctx, &g, &pack, list, names, json),
        Command::Check {
            pack,
            no_download,
            json,
        } => check::run(&ctx, &g, &pack, no_download, json),
        Command::Updates {
            pack,
            allow_beta,
            json,
        } => updates::list(&ctx, &g, &pack, allow_beta, json),
        Command::Update {
            pack,
            mods,
            output,
            allow_beta,
            dry_run,
        } => updates::apply(
            &ctx,
            &g,
            &pack,
            &mods,
            output.as_deref(),
            allow_beta,
            dry_run,
        ),
        Command::UpgradeCheck {
            pack,
            to,
            to_loader,
            json,
        } => updates::upgrade_check(&ctx, &g, &pack, &to, to_loader.as_deref(), json),
        Command::Recommend {
            pack,
            only,
            limit,
            mods,
            json,
        } => recommend::run(&ctx, &g, &pack, only, limit, mods, json),
        Command::Optimize {
            pack,
            apply,
            output,
            remove_obsolete,
            json,
        } => optimize::run(
            &ctx,
            &g,
            &pack,
            apply,
            output.as_deref(),
            remove_obsolete,
            json,
        ),
        Command::Search {
            query,
            kind,
            source,
            limit,
            json,
        } => search::run(&ctx, &g, &query, kind, source, limit, json),
        Command::Add {
            pack,
            projects,
            output,
            no_deps,
            allow_beta,
        } => add::add(
            &ctx,
            &g,
            &pack,
            &projects,
            output.as_deref(),
            no_deps,
            allow_beta,
        ),
        Command::Remove { pack, mods, output } => {
            add::remove(&ctx, &g, &pack, &mods, output.as_deref())
        }
        Command::Convert {
            pack,
            to,
            output,
            keep_cf_urls,
        } => convert::run(&ctx, &g, &pack, to, output.as_deref(), keep_cf_urls),
        Command::ServerPack {
            pack,
            output,
            no_loader,
            memory,
        } => install::server_pack(&ctx, &g, &pack, &output, no_loader, memory.as_deref()),
        Command::ServerFlags {
            pack,
            memory,
            gc,
            json,
        } => serverflags::run(&g, &pack, memory.as_deref(), gc, json),
        Command::Install {
            pack,
            output,
            side,
            prism,
        } => install::install(&ctx, &g, &pack, &output, side, prism),
        Command::Diff {
            old,
            new,
            output,
            json,
        } => diff::run(&ctx, &g, &old, &new, output.as_deref(), json),
        Command::Modlist {
            pack,
            format,
            output,
        } => modlist::run(&ctx, &g, &pack, format, output.as_deref()),
        Command::Scan { paths, json } => scan::run(&ctx, &paths, json),
        Command::Crash { log, pack, json } => crash::run(&ctx, &g, &log, pack.as_deref(), json),
        Command::Instances {
            folders,
            logs,
            json,
        } => instances::run(&folders, logs, json),
        Command::Cache { action } => cache(&ctx, action),
    }
}

/// Reads a pack and applies --mc / --loader.
pub fn load(g: &Global, path: &Path) -> Result<Pack> {
    let mut pack = crate::pack::read(path)?;
    if let Some(mc) = &g.mc {
        pack.minecraft = mc.clone();
    }
    if let Some(l) = &g.loader {
        match Loader::parse(l) {
            Some(l) => pack.loader = l,
            None => bail!("unknown loader '{l}'. Use fabric, quilt, forge or neoforge."),
        }
    }
    Ok(pack)
}

/// Loaders to ask Modrinth for, given the pack's loader.
pub fn mr_loaders(pack: &Pack) -> Vec<&'static str> {
    pack.loader.accepts().iter().map(|l| l.modrinth()).collect()
}

pub fn print_pack_header(cmd: &str, pack: &Pack) {
    let name = if pack.name.is_empty() {
        "(unnamed pack)"
    } else {
        &pack.name
    };
    let ver = if pack.version.is_empty() {
        String::new()
    } else {
        format!(" {}", pack.version)
    };
    crate::report::header(&format!(
        "{} {cmd}: {name}{ver} ({}, {})",
        crate::brand::NAME,
        pack.platform(),
        pack.format
    ));
}

fn cache(ctx: &Ctx, action: crate::CacheAction) -> Result<i32> {
    let Some(dir) = ctx.net.cache_dir() else {
        println!("The cache is turned off (--no-cache) or there's no cache folder on this system.");
        return Ok(0);
    };
    match action {
        crate::CacheAction::Info => {
            let (files, bytes) = crate::net::cache_usage(dir);
            println!("Cache folder: {}", dir.display());
            println!("{files} files, {}", crate::report::size(bytes));
            println!("Set {} to put it somewhere else.", crate::brand::CACHE_ENV);
        }
        crate::CacheAction::Clear => {
            crate::net::clear_cache(dir)?;
            println!("Cleared {}", dir.display());
        }
    }
    Ok(0)
}

/// Writes a pack in the format the path asks for. Gives back notes worth showing.
pub fn write_pack(ctx: &Ctx, pack: &Pack, out: &Path) -> Result<(Format, Vec<String>)> {
    let format = crate::pack::format_for(out, pack.format);
    let fetch = |e: &crate::model::Entry| ctx.fetch(e);
    ctx.net.check_cancel()?;
    let notes = crate::pack::write(pack, out, format, &fetch)?;
    Ok((format, notes))
}

/// Writes a pack and prints what happened.
pub fn save(ctx: &Ctx, pack: &Pack, out: &Path) -> Result<()> {
    let (format, notes) = write_pack(ctx, pack, out)?;
    for n in notes {
        println!("  {} {n}", crate::report::dim("note:"));
    }
    println!("Wrote {} ({format})", out.display());
    Ok(())
}

/// Newest stable loader version for a Minecraft version, from the loader's own site.
pub fn latest_loader_version(ctx: &Ctx, loader: Loader, mc: &str) -> Result<String> {
    use crate::net::DAY;
    match loader {
        Loader::Fabric => {
            let v = ctx.net.get_json(
                &format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"),
                &[],
                &[],
                DAY,
            )?;
            v.as_array()
                .and_then(|a| {
                    a.iter()
                        .find(|x| x["loader"]["stable"].as_bool() == Some(true))
                        .or(a.first())
                })
                .and_then(|x| x["loader"]["version"].as_str())
                .map(String::from)
                .ok_or_else(|| anyhow::anyhow!("Fabric has no loader for Minecraft {mc}"))
        }
        Loader::Quilt => {
            let v = ctx.net.get_json(
                &format!("https://meta.quiltmc.org/v3/versions/loader/{mc}"),
                &[],
                &[],
                DAY,
            )?;
            v.as_array()
                .and_then(|a| {
                    a.iter()
                        .map(|x| x["loader"]["version"].as_str().unwrap_or(""))
                        .find(|s| !s.is_empty() && !s.contains('-'))
                })
                .map(String::from)
                .ok_or_else(|| anyhow::anyhow!("Quilt has no loader for Minecraft {mc}"))
        }
        Loader::NeoForge | Loader::Forge => {
            bail!("look up the {loader} version on its website and pass it with --loader-version")
        }
        Loader::Vanilla => Ok(String::new()),
    }
}

fn new_pack(
    ctx: &Ctx,
    g: &Global,
    out: &Path,
    name: Option<String>,
    loader_version: Option<String>,
) -> Result<i32> {
    if out.exists() && !(out.is_dir() && std::fs::read_dir(out)?.next().is_none()) {
        bail!("{} already exists; pick a new path.", out.display());
    }
    let Some(mc) = g.mc.clone() else {
        bail!("say which Minecraft version with --mc, for example --mc 1.21.1");
    };
    let loader = match &g.loader {
        Some(l) => Loader::parse(l).ok_or_else(|| {
            anyhow::anyhow!("unknown loader '{l}'. Use fabric, quilt, forge or neoforge.")
        })?,
        None => bail!("say which loader with --loader fabric|quilt|forge|neoforge"),
    };
    let pack = blank_pack(ctx, out, name, &mc, loader, loader_version)?;
    if pack.format == Format::Folder {
        create_folder(&pack, out)?;
        println!("Created {} ({})", out.display(), pack.platform());
        return Ok(0);
    }
    save(ctx, &pack, out)?;
    println!(
        "Next: {} add {} <mods...>",
        crate::brand::BIN,
        check::shell_quote(&out.display().to_string())
    );
    Ok(0)
}

/// An empty pack for a path, with the newest loader version filled in.
pub fn blank_pack(
    ctx: &Ctx,
    out: &Path,
    name: Option<String>,
    mc: &str,
    loader: Loader,
    loader_version: Option<String>,
) -> Result<Pack> {
    let mut pack = Pack::new(crate::pack::format_for(out, Format::Folder));
    pack.name = name.unwrap_or_else(|| {
        out.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "New pack".into())
    });
    pack.version = "1.0.0".into();
    pack.minecraft = mc.to_string();
    pack.loader = loader;
    pack.loader_version = match loader_version {
        Some(v) => v,
        None => latest_loader_version(ctx, loader, mc)?,
    };
    Ok(pack)
}

/// The files a new instance folder starts with.
pub fn create_folder(pack: &Pack, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("mods"))?;
    let mmc = install::prism_components(pack);
    crate::net::write_atomic(
        &out.join("mmc-pack.json"),
        serde_json::to_string_pretty(&mmc)?.as_bytes(),
    )?;
    crate::net::write_atomic(
        &out.join("instance.cfg"),
        format!("InstanceType=OneSix\nname={}\n", pack.name).as_bytes(),
    )
}
