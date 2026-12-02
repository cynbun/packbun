use crate::Global;
use crate::analyze::{Ctx, Jars, Want, analyze, display_file_name};
use crate::model::{Kind, OverrideSide};
use crate::report::{self, bold, dim};
use anyhow::Result;
use serde_json::json;
use std::path::Path;

pub fn run(ctx: &Ctx, g: &Global, path: &Path, list: bool, names: bool, json: bool) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let a = if names {
        Some(analyze(
            ctx,
            &mut pack,
            &Want {
                jars: Jars::Cached,
                modrinth: true,
                curseforge: true,
            },
        ))
    } else {
        crate::analyze::resolve_curseforge(ctx, &mut pack);
        None
    };
    let kinds = [
        Kind::Mod,
        Kind::ResourcePack,
        Kind::ShaderPack,
        Kind::DataPack,
        Kind::Other,
    ];
    let known_size: u64 = pack.entries.iter().filter_map(|e| e.size).sum();
    let override_size: u64 = pack.overrides.iter().map(|o| o.bytes.len() as u64).sum();
    let bundled = pack.entries.iter().filter(|e| e.bytes.is_some()).count();
    let disabled = pack.entries.iter().filter(|e| e.is_disabled()).count();
    let client_only = pack.entries.iter().filter(|e| e.env.client_only()).count();
    let name_of = |i: usize| match &a {
        Some(a) => a.name(&pack, i),
        None => display_file_name(&pack.entries[i]),
    };

    if json {
        let entries: Vec<_> = (0..pack.entries.len())
            .map(|i| {
                let e = &pack.entries[i];
                json!({
                    "name": name_of(i),
                    "path": e.path,
                    "kind": e.kind,
                    "size": e.size,
                    "sha1": e.hashes.sha1,
                    "env": e.env,
                    "bundled": e.bytes.is_some(),
                    "modrinth": e.source.modrinth,
                    "curseforge": e.source.curseforge,
                    "page": e.page,
                })
            })
            .collect();
        report::json_out(&json!({
            "name": pack.name,
            "version": pack.version,
            "author": pack.author,
            "format": pack.format.to_string(),
            "minecraft": pack.minecraft,
            "loader": pack.loader,
            "loader_version": pack.loader_version,
            "counts": kinds.iter().map(|k| (k.label(), pack.count(*k))).collect::<std::collections::BTreeMap<_, _>>(),
            "overrides": pack.overrides.len(),
            "entries": entries,
            "notes": ctx.take_notes(),
        }))?;
        return Ok(0);
    }

    super::print_pack_header("info", &pack);
    if !pack.summary.is_empty() {
        println!("{}", pack.summary);
    }
    if !pack.author.is_empty() {
        println!("Author: {}", pack.author);
    }
    println!();
    for k in kinds {
        let n = pack.count(k);
        if n > 0 {
            println!("  {:<14} {n}", format!("{}s", k.label()));
        }
    }
    println!(
        "  {:<14} {} ({})",
        "config files",
        pack.overrides.len(),
        report::size(override_size)
    );
    let per_side = |s| pack.overrides.iter().filter(|o| o.side == s).count();
    if per_side(OverrideSide::Client) + per_side(OverrideSide::Server) > 0 {
        println!(
            "  {:<14} {} client-only, {} server-only",
            "",
            per_side(OverrideSide::Client),
            per_side(OverrideSide::Server)
        );
    }
    if known_size > 0 {
        println!("  {:<14} {}", "download size", report::size(known_size));
    }
    if bundled > 0 {
        println!(
            "  {:<14} {bundled} (carried inside the pack, not downloaded)",
            "bundled files"
        );
    }
    if client_only > 0 {
        println!("  {:<14} {client_only}", "client-only");
    }
    if disabled > 0 {
        println!("  {:<14} {disabled}", "disabled");
    }

    if list {
        for k in kinds {
            let idx: Vec<usize> = (0..pack.entries.len())
                .filter(|&i| pack.entries[i].kind == k)
                .collect();
            if idx.is_empty() {
                continue;
            }
            report::section(&format!("{}s", capitalize(k.label())));
            let mut rows: Vec<(String, usize)> = idx.iter().map(|&i| (name_of(i), i)).collect();
            rows.sort_by_key(|(n, _)| n.to_ascii_lowercase());
            for (name, i) in rows {
                let e = &pack.entries[i];
                let mut tags = Vec::new();
                if e.bytes.is_some() {
                    tags.push("bundled");
                }
                if e.env.client_only() {
                    tags.push("client");
                }
                if e.env.server_only() {
                    tags.push("server");
                }
                if e.optional {
                    tags.push("optional");
                }
                if e.is_disabled() {
                    tags.push("disabled");
                }
                if e.unresolved {
                    tags.push("CurseForge id only");
                }
                let tags = if tags.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", tags.join(", "))
                };
                println!("  {}{}  {}", bold(&name), tags, dim(e.file_name()));
            }
        }
    } else {
        println!();
        println!(
            "{}",
            dim("Use --list to see every file, --names to look up project names.")
        );
    }
    report::print_notes(&ctx.take_notes());
    Ok(0)
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
