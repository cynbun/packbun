use crate::Global;
use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::brand::BIN;
use crate::model::{Kind, Pack, SideSupport};
use crate::report::{self, Finding, Fix, Severity, dim};
use crate::rules::{self, Present};
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const JUNK_NAMES: &[&str] = &[".ds_store", "thumbs.db", "desktop.ini"];
const JUNK_DIRS: &[&str] = &[
    "logs/",
    "crash-reports/",
    "screenshots/",
    "saves/",
    ".cache/",
    "config/.cache/",
];

fn is_junk(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    let file = l.rsplit('/').next().unwrap_or(&l);
    JUNK_NAMES.contains(&file)
        || JUNK_DIRS
            .iter()
            .any(|d| l.starts_with(d) || l.contains(&format!("/{d}")))
        || file.ends_with(".log")
        || file.ends_with(".bak")
        || file.ends_with(".old")
}

#[derive(Clone)]
pub struct Plan {
    pub findings: Vec<Finding>,
    pub drop: HashSet<usize>,
    pub mark_client: Vec<usize>,
    pub relink: Vec<usize>,
    pub obsolete: Vec<usize>,
    pub junk: Vec<usize>,
}

fn better(a: &Analysis, pack: &Pack, x: usize, y: usize) -> usize {
    if let (Some(vx), Some(vy)) = (&a.infos[x].mr, &a.infos[y].mr) {
        return if vx.date_published >= vy.date_published {
            x
        } else {
            y
        };
    }
    let (sx, sy) = (a.version(pack, x), a.version(pack, y));
    if crate::version::compare(&sx, &sy) == std::cmp::Ordering::Less {
        y
    } else {
        x
    }
}

pub fn plan(pack: &Pack, a: &Analysis) -> Plan {
    let mut findings = Vec::new();
    let active: Vec<usize> = (0..pack.entries.len())
        .filter(|&i| !pack.entries[i].is_disabled())
        .collect();
    let mut drop: HashSet<usize> = (0..pack.entries.len())
        .filter(|&i| pack.entries[i].is_disabled())
        .collect();
    if !drop.is_empty() {
        findings.push(
            Finding::new(
                Severity::Tip,
                "disabled",
                format!("{} disabled file(s) are still in the pack", drop.len()),
            )
            .detail("They are downloaded by everyone and never loaded.")
            .hint("--apply drops them."),
        );
    }

    // Duplicates: same Modrinth project, or same primary mod id.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &i in &active {
        if let Some(v) = &a.infos[i].mr {
            groups
                .entry(format!("mr:{}", v.project_id))
                .or_default()
                .push(i);
        }
        if let Some(m) = a.meta(pack, i)
            && !m.id.is_empty()
        {
            groups.entry(format!("id:{}", m.id)).or_default().push(i);
        }
    }
    let mut dup_drop = HashSet::new();
    let mut kept = HashSet::new();
    for list in groups.values() {
        let mut list = list.clone();
        list.sort();
        list.dedup();
        // Files another group already decided to drop don't count here, so one
        // group can't drop the file another group kept.
        list.retain(|i| !dup_drop.contains(i));
        if list.len() < 2 {
            continue;
        }
        let keep = list
            .iter()
            .copied()
            .find(|i| kept.contains(i))
            .unwrap_or_else(|| {
                list.iter()
                    .copied()
                    .reduce(|x, y| better(a, pack, x, y))
                    .unwrap_or(list[0])
            });
        kept.insert(keep);
        let gone: Vec<usize> = list.iter().copied().filter(|&i| i != keep).collect();
        if gone.iter().all(|i| dup_drop.contains(i)) {
            continue;
        }
        findings.push(
            Finding::new(
                Severity::Warn,
                "duplicate",
                format!("{} is in the pack {} times", a.name(pack, keep), list.len()),
            )
            .detail(format!(
                "keep {}\ndrop {}",
                pack.entries[keep].file_name(),
                gone.iter()
                    .map(|&i| pack.entries[i].file_name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .hint("--apply keeps the newest."),
        );
        dup_drop.extend(gone);
    }
    drop.extend(dup_drop);

    // Rules: overlaps and obsolete mods.
    let mut obsolete = Vec::new();
    for f in super::check::rule_findings(pack, a, &active) {
        if f.code == "obsolete" {
            for s in &f.subjects {
                if let Some(i) = pack.entries.iter().position(|e| &e.path == s) {
                    obsolete.push(i);
                }
            }
        }
        findings.push(f);
    }
    if !obsolete.is_empty() {
        findings.push(
            Finding::new(
                Severity::Tip,
                "obsolete",
                format!("{} obsolete mod(s) can go", obsolete.len()),
            )
            .hint("--apply --remove-obsolete removes them. Check nothing depends on them first."),
        );
    }

    // Client-only mods that servers would still download.
    let mark_client: Vec<usize> = active
        .iter()
        .copied()
        .filter(|&i| pack.entries[i].kind == Kind::Mod && !drop.contains(&i))
        .filter(|&i| !pack.entries[i].env.client_only() && a.client_only(pack, i))
        .collect();
    if !mark_client.is_empty() {
        let names: Vec<String> = mark_client
            .iter()
            .take(8)
            .map(|&i| a.name(pack, i))
            .collect();
        findings.push(
            Finding::new(
                Severity::Tip,
                "client-only",
                format!("{} client-only mod(s) aren't marked client-only", mark_client.len()),
            )
            .detail(format!(
                "{}{}",
                names.join(", "),
                if mark_client.len() > 8 { ", ..." } else { "" }
            ))
            .hint(format!("--apply marks them so servers skip them; `{BIN} server-pack` leaves them out either way.")),
        );
    }

    // Bundled jars that could be downloads.
    let relink: Vec<usize> = active
        .iter()
        .copied()
        .filter(|&i| !drop.contains(&i) && pack.entries[i].bytes.is_some())
        .filter(|&i| {
            let e = &pack.entries[i];
            a.infos[i].mr.as_ref().is_some_and(|v| {
                e.hashes
                    .sha1
                    .as_ref()
                    .is_some_and(|h| v.file_by_sha1(h).is_some())
            })
        })
        .collect();
    if !relink.is_empty() {
        let saved: u64 = relink.iter().filter_map(|&i| pack.entries[i].size).sum();
        findings.push(
            Finding::new(
                Severity::Tip,
                "bundled-on-modrinth",
                format!(
                    "{} file(s) are bundled in overrides but exist on Modrinth ({} could be downloads instead)",
                    relink.len(),
                    report::size(saved)
                ),
            )
            .detail(relink.iter().take(6).map(|&i| pack.entries[i].file_name()).collect::<Vec<_>>().join(", "))
            .hint("--apply turns them into Modrinth downloads (smaller pack, no redistribution question)."),
        );
    }

    // Junk in overrides.
    let junk: Vec<usize> = pack
        .overrides
        .iter()
        .enumerate()
        .filter(|(_, o)| is_junk(&o.path))
        .map(|(i, _)| i)
        .collect();
    if !junk.is_empty() {
        findings.push(
            Finding::new(
                Severity::Tip,
                "junk-overrides",
                format!(
                    "{} file(s) in overrides look like leftovers (logs, backups, OS files)",
                    junk.len()
                ),
            )
            .detail(
                junk.iter()
                    .take(6)
                    .map(|&i| pack.overrides[i].path.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .hint("--apply removes them."),
        );
    }
    if pack.overrides.iter().any(|o| o.path == "options.txt") {
        findings.push(
            Finding::new(Severity::Info, "options-txt", "The pack ships options.txt")
                .detail("Launchers apply it on install and often on every update, which resets players' video settings and key binds.")
                .hint("Ship defaults through a mod like Default Options or Yosbr instead, if that bothers your players."),
        );
    }

    // Big files.
    for &i in &active {
        let e = &pack.entries[i];
        if matches!(e.kind, Kind::ResourcePack | Kind::ShaderPack)
            && e.size.unwrap_or(0) > 100 * 1024 * 1024
        {
            findings.push(
                Finding::new(
                    Severity::Info,
                    "large-file",
                    format!(
                        "{} is {}",
                        a.name(pack, i),
                        report::size(e.size.unwrap_or(0))
                    ),
                )
                .detail("Large resource packs slow down resource reloads and use a lot of VRAM.")
                .hint("Consider a lower resolution version, or make it optional."),
            );
        }
    }

    // Missing performance mods (offline guess; `recommend` checks availability).
    let mut present = Present::default();
    for &i in &active {
        for id in a.ids(pack, i) {
            present.insert(&id);
        }
    }
    let missing: Vec<&str> = rules::rules()
        .perf
        .iter()
        .filter(|p| present.any(&p.present).is_empty())
        .map(|p| p.name.as_str())
        .collect();
    if !missing.is_empty() && pack.count(Kind::Mod) > 0 {
        findings.push(
            Finding::new(
                Severity::Tip,
                "perf-mods",
                format!("Common performance mods not in the pack: {}", missing.join(", ")),
            )
            .hint(format!("`{BIN} recommend <pack> --only perf` checks which exist for your loader and version."))
            .fix(Fix::Recommend),
        );
    }

    Plan {
        findings,
        drop,
        mark_client,
        relink,
        obsolete,
        junk,
    }
}

pub fn java_for(mc: &str) -> u32 {
    use crate::version::compare;
    use std::cmp::Ordering::Less;
    if mc.is_empty() {
        return 21;
    }
    // From Mojang's version data.
    if compare(mc, "26.1") != Less {
        25
    } else if compare(mc, "1.20.5") != Less {
        21
    } else if compare(mc, "1.18") != Less {
        17
    } else if compare(mc, "1.17") != Less {
        16
    } else {
        8
    }
}

pub fn memory_for(mods: usize, shaders: bool) -> u32 {
    let base = match mods {
        0..=40 => 4,
        41..=120 => 6,
        121..=220 => 8,
        _ => 10,
    };
    if shaders && base < 8 { base + 1 } else { base }
}

pub fn jvm_flags(java: u32) -> &'static str {
    if java >= 17 {
        "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions \
-XX:+DisableExplicitGC -XX:+AlwaysPreTouch -XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 \
-XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20 -XX:InitiatingHeapOccupancyPercent=15"
    } else {
        "-XX:+UseG1GC -XX:+UnlockExperimentalVMOptions -XX:G1NewSizePercent=20 -XX:G1ReservePercent=20 \
-XX:MaxGCPauseMillis=50 -XX:G1HeapRegionSize=32M"
    }
}

fn print_jvm(pack: &Pack) {
    let mods = pack.mods().filter(|e| !e.is_disabled()).count();
    let shaders = pack.count(Kind::ShaderPack) > 0;
    let java = java_for(&pack.minecraft);
    let mem = memory_for(mods, shaders);
    report::section("Java and memory");
    println!(
        "  Java:    {java}{}",
        if pack.minecraft.is_empty() {
            " (MC version unknown, guessed)"
        } else {
            ""
        }
    );
    println!(
        "  Memory:  -Xmx{mem}G for {mods} mods{}",
        if shaders { " with shaders" } else { "" }
    );
    println!(
        "           {}",
        dim(
            "More isn't better: past what the pack needs, a bigger heap only makes GC pauses longer."
        )
    );
    println!(
        "           {}",
        dim("Leave at least 4 GB for the OS. Servers: set -Xms to the same value as -Xmx.")
    );
    println!("  Flags:   {}", jvm_flags(java));
    if java >= 21 {
        let zgc = if java >= 24 {
            "-XX:+UseZGC"
        } else {
            "-XX:+UseZGC -XX:+ZGenerational"
        };
        println!(
            "  {}",
            dim(&format!(
                "On Java 21+ with 16 GB or more RAM, {zgc} is a good alternative to the G1 flags."
            ))
        );
        println!(
            "  {}",
            dim(&format!("For a server: {BIN} server-flags <pack>"))
        );
    }
}

pub fn run(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    apply: bool,
    output: Option<&Path>,
    remove_obsolete: bool,
    json: bool,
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
    let p = plan(&pack, &a);
    if json {
        let java = java_for(&pack.minecraft);
        let mods = pack.mods().filter(|e| !e.is_disabled()).count();
        report::json_out(&serde_json::json!({
            "findings": p.findings,
            "jvm": {
                "java": java,
                "memory_gb": memory_for(mods, pack.count(Kind::ShaderPack) > 0),
                "flags": jvm_flags(java),
            },
            "notes": ctx.take_notes(),
        }))?;
        if !apply {
            return Ok(0);
        }
    } else {
        super::print_pack_header("optimize", &pack);
        println!();
        if p.findings.is_empty() {
            println!("Nothing to clean up.");
        } else {
            report::print_findings(&p.findings);
        }
        print_jvm(&pack);
        report::print_notes(&ctx.take_notes());
    }
    if !apply {
        if !p.findings.is_empty() && !json {
            println!();
            println!(
                "{}",
                dim("Run again with --apply -o <output> to write a cleaned-up copy.")
            );
        }
        return Ok(0);
    }

    let changes = apply_plan(&mut pack, &a, &p, remove_obsolete);
    if changes.is_empty() {
        println!();
        println!("Nothing to apply.");
        return Ok(0);
    }
    let out = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| crate::pack::sibling_path(path, "optimized", pack.format));
    if !json {
        println!();
        for c in &changes {
            println!("  {c}");
        }
    }
    super::save(ctx, &pack, &out)?;
    Ok(0)
}

/// Does what the plan says (in memory) and lists the changes.
pub fn apply_plan(pack: &mut Pack, a: &Analysis, p: &Plan, remove_obsolete: bool) -> Vec<String> {
    let mut changes = Vec::new();
    for &i in &p.mark_client {
        pack.entries[i].env.server = SideSupport::Unsupported;
        if pack.entries[i].env.client == SideSupport::Unknown {
            pack.entries[i].env.client = SideSupport::Required;
        }
    }
    if !p.mark_client.is_empty() {
        changes.push(format!("marked {} mod(s) client-only", p.mark_client.len()));
    }
    for &i in &p.relink {
        let Some(v) = a.infos[i].mr.clone() else {
            continue;
        };
        let e = &mut pack.entries[i];
        let Some(f) = e
            .hashes
            .sha1
            .as_ref()
            .and_then(|h| v.file_by_sha1(h))
            .cloned()
        else {
            continue;
        };
        e.hashes.sha512 = Some(f.hashes.sha512.clone());
        e.size = Some(f.size);
        e.source.urls = vec![f.url.clone()];
        e.bytes = None;
    }
    if !p.relink.is_empty() {
        changes.push(format!(
            "turned {} bundled file(s) into downloads",
            p.relink.len()
        ));
    }
    let mut drop = p.drop.clone();
    if remove_obsolete {
        drop.extend(p.obsolete.iter().copied());
        if !p.obsolete.is_empty() {
            changes.push(format!("removed {} obsolete mod(s)", p.obsolete.len()));
        }
    }
    if !drop.is_empty() {
        changes.push(format!(
            "dropped {} file(s) (duplicates, disabled{})",
            drop.len(),
            if remove_obsolete { ", obsolete" } else { "" }
        ));
    }
    let mut idx = 0;
    pack.entries.retain(|_| {
        let keep = !drop.contains(&idx);
        idx += 1;
        keep
    });
    let junk: HashSet<usize> = p.junk.iter().copied().collect();
    let mut idx = 0;
    pack.overrides.retain(|_| {
        let keep = !junk.contains(&idx);
        idx += 1;
        keep
    });
    if !junk.is_empty() {
        changes.push(format!("removed {} junk override file(s)", junk.len()));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_detection() {
        assert!(is_junk("logs/latest.log"));
        assert!(is_junk("config/.DS_Store"));
        assert!(is_junk("config/foo.toml.bak"));
        assert!(!is_junk("config/foo.toml"));
        assert!(!is_junk("kubejs/server_scripts/a.js"));
    }

    #[test]
    fn jvm_numbers() {
        assert_eq!(java_for("26.1"), 25);
        assert_eq!(java_for("1.21.1"), 21);
        assert_eq!(java_for("1.20.1"), 17);
        assert_eq!(java_for("1.12.2"), 8);
        assert_eq!(memory_for(30, false), 4);
        assert_eq!(memory_for(150, true), 8);
    }
}
