use crate::Global;
use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::brand::BIN;
use crate::meta::{DepKind, Detected, ModMeta};
use crate::model::{Kind, Loader, Pack};
use crate::report::{self, Finding, Fix, Severity};
use crate::rules::{self, norm};
use anyhow::Result;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub fn run(ctx: &Ctx, g: &Global, path: &Path, no_download: bool, json: bool) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let Checked {
        analysis: a,
        findings,
    } = check_pack(ctx, &mut pack, no_download);
    let notes = ctx.take_notes();
    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    if json {
        report::json_out(&serde_json::json!({
            "pack": pack.name,
            "minecraft": pack.minecraft,
            "loader": pack.loader,
            "findings": findings,
            "notes": notes,
        }))?;
    } else {
        super::print_pack_header("check", &pack);
        let mods = pack.count(Kind::Mod);
        let with_meta = a.infos.iter().filter(|i| i.meta.is_some()).count();
        let on_mr = a.infos.iter().filter(|i| i.mr.is_some()).count();
        println!(
            "{} {mods} mods, {with_meta} with jar metadata, {on_mr} files found on Modrinth",
            report::dim("checked")
        );
        println!();
        if findings.is_empty() {
            println!("No problems found.");
        } else {
            report::print_findings(&findings);
            println!();
            println!("{}", report::summary_line(&findings));
        }
        report::print_notes(&notes);
    }
    Ok(if errors > 0 { 1 } else { 0 })
}

pub struct Checked {
    pub analysis: Analysis,
    pub findings: Vec<Finding>,
}

/// Looks everything up and runs all checks. What couldn't be looked up ends
/// up in the context's notes.
pub fn check_pack(ctx: &Ctx, pack: &mut Pack, no_download: bool) -> Checked {
    let analysis = analyze(
        ctx,
        pack,
        &Want {
            jars: if no_download {
                Jars::Cached
            } else {
                Jars::Download
            },
            modrinth: true,
            curseforge: true,
        },
    );
    let names = missing_project_names(ctx, pack, &analysis);
    let findings = findings(pack, &analysis, &names);
    Checked { analysis, findings }
}

/// Titles for Modrinth projects that other files depend on but aren't in the pack.
fn missing_project_names(ctx: &Ctx, pack: &Pack, a: &Analysis) -> HashMap<String, String> {
    let have: HashSet<&str> = a
        .infos
        .iter()
        .filter_map(|i| i.mr.as_ref().map(|v| v.project_id.as_str()))
        .collect();
    let want: Vec<String> = a
        .infos
        .iter()
        .flat_map(|i| i.mr.iter().flat_map(|v| v.dependencies.iter()))
        .filter(|d| d.dependency_type == "required" || d.dependency_type == "incompatible")
        .filter_map(|d| d.project_id.clone())
        .filter(|id| !have.contains(id.as_str()))
        .collect();
    let _ = pack;
    if want.is_empty() {
        return HashMap::new();
    }
    ctx.mr()
        .projects(&want)
        .map(|m| m.into_iter().map(|(k, p)| (k, p.title)).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
struct Provider {
    entry: usize,
    version: String,
    nested: bool,
    primary: bool,
}

fn add_providers(
    map: &mut HashMap<String, Vec<Provider>>,
    m: &ModMeta,
    entry: usize,
    nested: bool,
) {
    map.entry(m.id.clone()).or_default().push(Provider {
        entry,
        version: m.version.clone(),
        nested,
        primary: true,
    });
    for p in &m.provides {
        map.entry(p.clone()).or_default().push(Provider {
            entry,
            version: m.version.clone(),
            nested,
            primary: false,
        });
    }
    for n in &m.nested {
        add_providers(map, n, entry, true);
    }
}

fn forge_on_neo(pack: &Pack) -> bool {
    pack.loader == Loader::NeoForge && pack.minecraft == "1.20.1"
}

/// All checks. Pure: works only from the pack and what `analyze` found.
pub fn findings(pack: &Pack, a: &Analysis, mr_names: &HashMap<String, String>) -> Vec<Finding> {
    let mut out = Vec::new();
    let active: Vec<usize> = (0..pack.entries.len())
        .filter(|&i| !pack.entries[i].is_disabled())
        .collect();
    let pack_arg = pack
        .origin
        .as_ref()
        .map(|p| shell_quote(&p.display().to_string()))
        .unwrap_or_else(|| "<pack>".into());
    let name = |i: usize| a.name(pack, i);

    let has_connector = active
        .iter()
        .any(|&i| a.ids(pack, i).iter().any(|id| id == "connector"));

    // Metadata for the pack's loader, and wrong-loader jars.
    let mut metas: Vec<(usize, &ModMeta)> = Vec::new();
    for &i in &active {
        let e = &pack.entries[i];
        if e.kind != Kind::Mod {
            continue;
        }
        match &a.infos[i].meta {
            Some(d @ Detected::Mod(list)) => {
                let m = d.for_loader(pack.loader).or_else(|| {
                    forge_on_neo(pack)
                        .then(|| list.iter().find(|m| m.loader == Loader::Forge))
                        .flatten()
                });
                match m {
                    Some(m) => {
                        // A Forge jar can hold several mods; register all of them
                        // for the chosen loader, not just the first.
                        for x in list.iter().filter(|x| x.loader == m.loader) {
                            metas.push((i, x));
                        }
                    }
                    None if pack.loader == Loader::Vanilla => {}
                    None => {
                        let built: Vec<String> = d.loaders().iter().map(|l| l.to_string()).collect();
                        let fabric_jar = d.loaders().iter().any(|l| matches!(l, Loader::Fabric | Loader::Quilt));
                        if has_connector && fabric_jar {
                            out.push(
                                Finding::new(Severity::Info, "wrong-loader", format!("{} is a Fabric mod, loaded through Sinytra Connector", name(i)))
                                    .subject(e.path.clone()),
                            );
                        } else {
                            out.push(
                                Finding::new(
                                    Severity::Error,
                                    "wrong-loader",
                                    format!("{} is built for {}, but the pack runs {}", name(i), built.join("/"), pack.loader),
                                )
                                .detail(e.path.clone())
                                .hint(format!("Get the {} build of this mod, or remove it.", pack.loader))
                                .subject(e.path.clone()),
                            );
                        }
                    }
                }
            }
            Some(Detected::ResourcePack { .. }) => out.push(
                Finding::new(Severity::Warn, "wrong-folder", format!("{} is a resource pack sitting in mods/", e.file_name()))
                    .hint("Move it to resourcepacks/.")
                    .subject(e.path.clone()),
            ),
            Some(Detected::ShaderPack) => out.push(
                Finding::new(Severity::Warn, "wrong-folder", format!("{} is a shader pack sitting in mods/", e.file_name()))
                    .hint("Move it to shaderpacks/.")
                    .subject(e.path.clone()),
            ),
            Some(Detected::DataPack { .. }) => out.push(
                Finding::new(Severity::Warn, "wrong-folder", format!("{} is a data pack sitting in mods/", e.file_name()))
                    .hint("Data packs go in a world's datapacks folder, or use a global data pack mod such as Paxi or Open Loader.")
                    .subject(e.path.clone()),
            ),
            Some(Detected::Unknown) => out.push(
                Finding::new(Severity::Info, "not-a-mod", format!("{} has no mod metadata", e.file_name()))
                    .detail("It may be a library, a core mod, or a broken download.")
                    .subject(e.path.clone()),
            ),
            None => {}
        }
    }

    // Who provides which mod id.
    let mut providers: HashMap<String, Vec<Provider>> = HashMap::new();
    for (i, m) in &metas {
        add_providers(&mut providers, m, *i, false);
    }
    // Platform ids.
    let mut platform: HashMap<&str, String> = HashMap::new();
    platform.insert("minecraft", pack.minecraft.clone());
    match pack.loader {
        Loader::Fabric => {
            platform.insert("fabricloader", pack.loader_version.clone());
        }
        Loader::Quilt => {
            platform.insert("quilt_loader", pack.loader_version.clone());
            platform.insert("fabricloader", String::new());
        }
        Loader::Forge => {
            platform.insert("forge", pack.loader_version.clone());
        }
        Loader::NeoForge => {
            platform.insert("neoforge", pack.loader_version.clone());
            if pack.minecraft == "1.20.1" {
                platform.insert("forge", String::new());
            }
        }
        Loader::Vanilla => {}
    }

    // Dependencies.
    for (i, m) in &metas {
        let i = *i;
        for d in &m.deps {
            if matches!(d.id.as_str(), "java" | "javafml" | "lowcodefml" | "") {
                continue;
            }
            if let Some(have) = platform.get(d.id.as_str()) {
                if have.is_empty() || matches!(d.kind, DepKind::Optional | DepKind::Conflicts) {
                    continue;
                }
                let ok = d.matches(have);
                let what = if d.id == "minecraft" {
                    "Minecraft".to_string()
                } else {
                    format!("{} loader", pack.loader)
                };
                match d.kind {
                    DepKind::Required if !ok => out.push(
                        Finding::new(
                            Severity::Error,
                            if d.id == "minecraft" {
                                "mc-mismatch"
                            } else {
                                "loader-version"
                            },
                            format!(
                                "{} needs {what} {}, the pack has {have}",
                                name(i),
                                d.range_text()
                            ),
                        )
                        .hint(if d.id == "minecraft" {
                            format!("Get the build of {} for {have}, or remove it.", name(i))
                        } else {
                            format!("Raise the {} loader version in the pack.", pack.loader)
                        })
                        .subject(pack.entries[i].path.clone()),
                    ),
                    DepKind::Breaks if ok => out.push(
                        Finding::new(
                            Severity::Error,
                            "breaks",
                            format!(
                                "{} says it doesn't work with {what} {}",
                                name(i),
                                d.range_text()
                            ),
                        )
                        .subject(pack.entries[i].path.clone()),
                    ),
                    _ => {}
                }
                continue;
            }
            if crate::meta::is_platform_id(&d.id) {
                continue;
            }
            let found = providers.get(&d.id);
            match d.kind {
                DepKind::Required => match found {
                    None => out.push(
                        Finding::new(
                            Severity::Error,
                            "missing-dependency",
                            format!(
                                "{} needs {} ({}), which isn't in the pack",
                                name(i),
                                d.id,
                                d.range_text()
                            ),
                        )
                        .hint(format!("{BIN} add {pack_arg} {}", d.id))
                        .fix(Fix::Add(d.id.clone()))
                        .subject(pack.entries[i].path.clone()),
                    ),
                    Some(list) if !list.iter().any(|p| d.matches(&p.version)) => {
                        let have: Vec<String> = list
                            .iter()
                            .map(|p| {
                                if p.nested {
                                    format!("{} (bundled in {})", p.version, name(p.entry))
                                } else {
                                    p.version.clone()
                                }
                            })
                            .collect();
                        out.push(
                            Finding::new(
                                Severity::Error,
                                "version-mismatch",
                                format!("{} needs {} {}, the pack has {}", name(i), d.id, d.range_text(), have.join(", ")),
                            )
                            .hint(format!("Update one of them; `{BIN} updates {pack_arg}` lists what's available."))
                            .fix(Fix::Updates)
                            .subject(pack.entries[i].path.clone()),
                        );
                    }
                    _ => {}
                },
                DepKind::Breaks | DepKind::Conflicts => {
                    let Some(list) = found else { continue };
                    let hit: Vec<&Provider> = list
                        .iter()
                        .filter(|p| p.entry != i && (d.ranges.is_empty() || d.matches(&p.version)))
                        .collect();
                    if let Some(p) = hit.first() {
                        let hard = d.kind == DepKind::Breaks;
                        out.push(
                            Finding::new(
                                if hard {
                                    Severity::Error
                                } else {
                                    Severity::Warn
                                },
                                if hard { "breaks" } else { "conflicts" },
                                format!(
                                    "{} {} {} {}",
                                    name(i),
                                    if hard {
                                        "doesn't work with"
                                    } else {
                                        "warns against"
                                    },
                                    name(p.entry),
                                    if d.ranges.is_empty() {
                                        String::new()
                                    } else {
                                        format!("({})", d.range_text())
                                    }
                                ),
                            )
                            .hint(if hard {
                                "Remove one of the two, or update to versions that work together."
                            } else {
                                "Usually still loads, but expect bugs. Check the mod's page."
                            })
                            .subject(pack.entries[i].path.clone())
                            .subject(pack.entries[p.entry].path.clone()),
                        );
                    }
                }
                DepKind::Optional => {}
            }
        }
    }

    // Duplicate mod ids.
    let mut ids: Vec<&String> = providers.keys().collect();
    ids.sort();
    for id in ids {
        let list = &providers[id];
        let mut top: Vec<&Provider> = list.iter().filter(|p| !p.nested && p.primary).collect();
        top.sort_by_key(|p| p.entry);
        top.dedup_by_key(|p| p.entry);
        if top.len() >= 2 {
            let files: Vec<String> = top
                .iter()
                .map(|p| pack.entries[p.entry].file_name().to_string())
                .collect();
            out.push(
                Finding::new(
                    Severity::Error,
                    "duplicate-mod",
                    format!("Mod id '{id}' is in the pack {} times", top.len()),
                )
                .detail(files.join("\n"))
                .hint("Keep the newest file and delete the rest.")
                .subject(id.clone()),
            );
        } else if let Some(t) = top.first() {
            let newer: Vec<&Provider> = list
                .iter()
                .filter(|p| {
                    p.nested
                        && p.primary
                        && p.entry != t.entry
                        && crate::version::compare(&p.version, &t.version)
                            == std::cmp::Ordering::Greater
                })
                .collect();
            if let Some(n) = newer.first() {
                out.push(
                    Finding::new(
                        Severity::Info,
                        "nested-newer",
                        format!(
                            "{} {} in mods/ is older than the copy bundled in {} ({})",
                            id,
                            t.version,
                            name(n.entry),
                            n.version
                        ),
                    )
                    .detail("The loader uses the newest copy, so the file in mods/ is ignored.")
                    .hint("Remove the separate jar, or update it.")
                    .subject(pack.entries[t.entry].path.clone()),
                );
            }
        }
    }

    // Same Modrinth project twice.
    let mut by_project: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for &i in &active {
        if let Some(v) = &a.infos[i].mr {
            by_project.entry(v.project_id.as_str()).or_default().push(i);
        }
    }
    let flagged: HashSet<usize> = out
        .iter()
        .filter(|f| f.code == "duplicate-mod")
        .flat_map(|f| f.subjects.iter())
        .flat_map(|id| providers.get(id).into_iter().flatten().map(|p| p.entry))
        .collect();
    for list in by_project.values() {
        if list.len() >= 2 && !list.iter().all(|i| flagged.contains(i)) {
            let files: Vec<&str> = list.iter().map(|&i| pack.entries[i].file_name()).collect();
            out.push(
                Finding::new(
                    Severity::Error,
                    "duplicate-project",
                    format!("{} is in the pack {} times", name(list[0]), list.len()),
                )
                .detail(files.join("\n"))
                .hint("Keep one version.")
                .subject(pack.entries[list[0]].path.clone()),
            );
        }
    }

    // Modrinth and CurseForge declared data, for files without jar metadata
    // (and incompatibilities for all).
    let in_pack_mr: HashSet<&str> = active
        .iter()
        .filter_map(|&i| a.infos[i].mr.as_ref().map(|v| v.project_id.as_str()))
        .collect();
    let in_pack_cf: HashSet<u64> = active
        .iter()
        .filter_map(|&i| {
            pack.entries[i]
                .source
                .curseforge
                .as_ref()
                .map(|r| r.project_id)
        })
        .collect();
    let accepted: Vec<&str> = pack.loader.accepts().iter().map(|l| l.modrinth()).collect();
    for &i in &active {
        let e = &pack.entries[i];
        let has_meta = metas.iter().any(|(j, _)| *j == i);
        if let Some(v) = &a.infos[i].mr {
            for d in &v.dependencies {
                let Some(pid) = &d.project_id else { continue };
                let dname = mr_names.get(pid).cloned().unwrap_or_else(|| pid.clone());
                match d.dependency_type.as_str() {
                    "required"
                        if !has_meta
                            && !in_pack_mr.contains(pid.as_str())
                            && e.kind == Kind::Mod =>
                    {
                        out.push(
                            Finding::new(
                                Severity::Error,
                                "missing-dependency",
                                format!(
                                    "{} needs {dname} (per Modrinth), which isn't in the pack",
                                    name(i)
                                ),
                            )
                            .hint(format!("{BIN} add {pack_arg} {pid}"))
                            .fix(Fix::Add(pid.clone()))
                            .subject(e.path.clone()),
                        )
                    }
                    "incompatible" if in_pack_mr.contains(pid.as_str()) => out.push(
                        Finding::new(
                            Severity::Error,
                            "incompatible",
                            format!(
                                "{} is marked incompatible with {dname} on Modrinth",
                                name(i)
                            ),
                        )
                        .hint("Remove one of the two.")
                        .subject(e.path.clone()),
                    ),
                    _ => {}
                }
            }
            if e.kind == Kind::Mod && !has_meta && pack.loader != Loader::Vanilla {
                let loader_ok = v.loaders.iter().any(|l| accepted.contains(&l.as_str()))
                    || (forge_on_neo(pack) && v.loaders.iter().any(|l| l == "forge"));
                let is_mod_loader = v
                    .loaders
                    .iter()
                    .any(|l| matches!(l.as_str(), "fabric" | "quilt" | "forge" | "neoforge"));
                if !loader_ok && is_mod_loader && a.infos[i].meta.is_none() {
                    out.push(
                        Finding::new(
                            Severity::Error,
                            "wrong-loader",
                            format!(
                                "{} {} is for {}, but the pack runs {}",
                                name(i),
                                v.version_number,
                                v.loaders.join("/"),
                                pack.loader
                            ),
                        )
                        .hint(format!("Get the {} build, or remove it.", pack.loader))
                        .subject(e.path.clone()),
                    );
                }
                if !pack.minecraft.is_empty()
                    && !v.game_versions.is_empty()
                    && !v.game_versions.contains(&pack.minecraft)
                {
                    out.push(
                        Finding::new(
                            Severity::Warn,
                            "mc-mismatch",
                            format!(
                                "{} {} lists Minecraft {} on Modrinth, the pack is {}",
                                name(i),
                                v.version_number,
                                short_list(&v.game_versions),
                                pack.minecraft
                            ),
                        )
                        .hint("Often still works for patch versions, but check, or update it.")
                        .subject(e.path.clone()),
                    );
                }
            }
        } else if let Some(f) = &a.infos[i].cf {
            for d in &f.dependencies {
                match d.relation_type {
                    3 if !has_meta && !in_pack_cf.contains(&d.mod_id) && e.kind == Kind::Mod => out.push(
                        Finding::new(
                            Severity::Error,
                            "missing-dependency",
                            format!("{} needs CurseForge project {} (per CurseForge), which isn't in the pack", name(i), d.mod_id),
                        )
                        .hint(format!("See https://www.curseforge.com/projects/{} or `{BIN} add {pack_arg} cf:{}`", d.mod_id, d.mod_id))
                        .fix(Fix::Add(format!("cf:{}", d.mod_id)))
                        .subject(e.path.clone()),
                    ),
                    5 if in_pack_cf.contains(&d.mod_id) => out.push(
                        Finding::new(
                            Severity::Error,
                            "incompatible",
                            format!("{} is marked incompatible with CurseForge project {} on CurseForge", name(i), d.mod_id),
                        )
                        .subject(e.path.clone()),
                    ),
                    _ => {}
                }
            }
            if e.kind == Kind::Mod
                && !has_meta
                && pack.loader != Loader::Vanilla
                && !f.supports_loader(pack.loader)
            {
                out.push(
                    Finding::new(
                        Severity::Error,
                        "wrong-loader",
                        format!(
                            "{} is not listed for {} on CurseForge",
                            name(i),
                            pack.loader
                        ),
                    )
                    .subject(e.path.clone()),
                );
            }
        }
    }

    out.extend(rule_findings(pack, a, &active));

    let disabled = pack.entries.len() - active.len();
    if disabled > 0 {
        out.push(
            Finding::new(
                Severity::Info,
                "disabled",
                format!("{} disabled file(s) in the pack", disabled),
            )
            .hint(format!(
                "`{BIN} optimize --apply` drops them from the output."
            ))
            .fix(Fix::Optimize),
        );
    }
    if pack.minecraft.is_empty() {
        out.push(
            Finding::new(
                Severity::Warn,
                "unknown-mc",
                "The pack doesn't say which Minecraft version it's for",
            )
            .hint("Pass --mc <version> so version checks can run."),
        );
    }
    if pack.loader == Loader::Vanilla && pack.count(Kind::Mod) > 0 {
        out.push(
            Finding::new(
                Severity::Warn,
                "unknown-loader",
                "The pack has mods but no mod loader",
            )
            .hint("Pass --loader fabric|quilt|forge|neoforge."),
        );
    }
    out
}

/// Built-in rules from rules.toml.
pub fn rule_findings(pack: &Pack, a: &Analysis, active: &[usize]) -> Vec<Finding> {
    let r = rules::rules();
    let mut out = Vec::new();
    let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
    for &i in active {
        for id in a.ids(pack, i) {
            let v = owners.entry(norm(&id)).or_default();
            if !v.contains(&i) {
                v.push(i);
            }
        }
    }
    let who = |ids: &[String]| -> Vec<usize> {
        let mut v: Vec<usize> = ids
            .iter()
            .flat_map(|id| owners.get(&norm(id)).cloned().unwrap_or_default())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let names = |v: &[usize]| {
        v.iter()
            .map(|&i| a.name(pack, i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for c in &r.conflict {
        let x = who(&c.a);
        let y = who(&c.b);
        let y: Vec<usize> = y.into_iter().filter(|i| !x.contains(i)).collect();
        if !x.is_empty() && !y.is_empty() {
            out.push(
                Finding::new(c.severity, "known-conflict", c.title.clone())
                    .detail(format!("{} / {}", names(&x), names(&y)))
                    .hint(c.hint.clone()),
            );
        }
    }
    for ex in &r.exclusive {
        let v = who(&ex.mods);
        if v.len() >= 2 {
            out.push(
                Finding::new(ex.severity, "overlap", ex.title.clone())
                    .detail(names(&v))
                    .hint(ex.hint.clone()),
            );
        }
    }
    for o in &r.obsolete {
        let v = who(std::slice::from_ref(&o.id));
        if !v.is_empty()
            && !pack.minecraft.is_empty()
            && crate::version::compare(&pack.minecraft, &o.since) != std::cmp::Ordering::Less
        {
            out.push(
                Finding::new(
                    o.severity,
                    "obsolete",
                    format!("{} is probably not needed on {}", names(&v), pack.minecraft),
                )
                .detail(o.why.clone())
                .hint("Remove it unless another mod requires it.")
                .subject(pack.entries[v[0]].path.clone()),
            );
        }
    }
    out
}

fn short_list(v: &[String]) -> String {
    if v.len() <= 4 {
        v.join(", ")
    } else {
        format!("{}, ... {}", v[..2].join(", "), v[v.len() - 1])
    }
}

pub fn shell_quote(s: &str) -> String {
    if s.contains([' ', '\'', '"', '&', '(', ')']) {
        format!("\"{s}\"")
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::Info;
    use crate::meta::tests::make_jar;
    use crate::model::{Entry, Format};

    fn fabric_jar(json: &str) -> Detected {
        crate::meta::inspect(&make_jar(&[("fabric.mod.json", json)])).unwrap()
    }

    fn pack_with(jars: Vec<(&str, Detected)>) -> (Pack, Analysis) {
        let mut p = Pack::new(Format::Modrinth);
        p.minecraft = "1.21.1".into();
        p.loader = Loader::Fabric;
        p.loader_version = "0.16.9".into();
        let mut infos = Vec::new();
        for (file, d) in jars {
            p.entries.push(Entry::new(format!("mods/{file}")));
            infos.push(Info {
                meta: Some(d),
                ..Default::default()
            });
        }
        (p, Analysis { infos })
    }

    fn codes(f: &[Finding]) -> Vec<&str> {
        f.iter().map(|f| f.code.as_str()).collect()
    }

    #[test]
    fn missing_and_mismatched_deps() {
        let (p, a) = pack_with(vec![
            (
                "a.jar",
                fabric_jar(
                    r#"{"id":"a","version":"1.0","depends":{"minecraft":"1.21.x","fabricloader":">=0.15","b":">=2.0","c":"*"}}"#,
                ),
            ),
            ("b.jar", fabric_jar(r#"{"id":"b","version":"1.5"}"#)),
        ]);
        let f = findings(&p, &a, &HashMap::new());
        let c = codes(&f);
        assert!(c.contains(&"missing-dependency"), "{c:?}");
        assert!(c.contains(&"version-mismatch"), "{c:?}");
        assert!(!c.contains(&"mc-mismatch"));
    }

    #[test]
    fn mc_and_loader_version() {
        let (p, a) = pack_with(vec![(
            "a.jar",
            fabric_jar(
                r#"{"id":"a","version":"1","depends":{"minecraft":"~1.20.4","fabricloader":">=0.17"}}"#,
            ),
        )]);
        let c: Vec<String> = findings(&p, &a, &HashMap::new())
            .into_iter()
            .map(|f| f.code)
            .collect();
        assert!(c.contains(&"mc-mismatch".to_string()));
        assert!(c.contains(&"loader-version".to_string()));
    }

    #[test]
    fn breaks_and_duplicates() {
        let (p, a) = pack_with(vec![
            (
                "a.jar",
                fabric_jar(r#"{"id":"a","version":"1","breaks":{"b":"<2"}}"#),
            ),
            ("b.jar", fabric_jar(r#"{"id":"b","version":"1.0"}"#)),
            ("b2.jar", fabric_jar(r#"{"id":"b","version":"1.1"}"#)),
        ]);
        let f = findings(&p, &a, &HashMap::new());
        let c = codes(&f);
        assert!(c.contains(&"breaks"), "{c:?}");
        assert!(c.contains(&"duplicate-mod"), "{c:?}");
    }

    #[test]
    fn nested_jars_satisfy_deps_and_flag_duplicates() {
        let inner = make_jar(&[("fabric.mod.json", r#"{"id":"lib","version":"2.0"}"#)]);
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(&mut buf);
            let o: zip::write::SimpleFileOptions = Default::default();
            w.start_file("fabric.mod.json", o).unwrap();
            w.write_all(br#"{"id":"outer","version":"1","jars":[{"file":"META-INF/jars/lib.jar"}],"depends":{"lib":">=2"}}"#)
                .unwrap();
            w.start_file("META-INF/jars/lib.jar", o).unwrap();
            w.write_all(&inner).unwrap();
            w.finish().unwrap();
        }
        let outer = crate::meta::inspect(&buf.into_inner()).unwrap();
        let (p, a) = pack_with(vec![
            ("outer.jar", outer),
            ("lib.jar", fabric_jar(r#"{"id":"lib","version":"1.0"}"#)),
        ]);
        let f = findings(&p, &a, &HashMap::new());
        let c = codes(&f);
        assert!(!c.contains(&"missing-dependency"), "{c:?}");
        assert!(c.contains(&"nested-newer"), "{c:?}");
    }

    #[test]
    fn wrong_loader_and_rules() {
        let forge = crate::meta::inspect(&make_jar(&[(
            "META-INF/mods.toml",
            "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\n[[mods]]\nmodId=\"forgeonly\"\nversion=\"1\"\n",
        )]))
        .unwrap();
        let (p, a) = pack_with(vec![
            ("forge.jar", forge),
            (
                "sodium.jar",
                fabric_jar(r#"{"id":"sodium","version":"0.6"}"#),
            ),
            (
                "optifabric.jar",
                fabric_jar(r#"{"id":"optifabric","version":"1"}"#),
            ),
            ("jm.jar", fabric_jar(r#"{"id":"journeymap","version":"1"}"#)),
            (
                "xm.jar",
                fabric_jar(r#"{"id":"xaerominimap","version":"1"}"#),
            ),
            ("phos.jar", fabric_jar(r#"{"id":"phosphor","version":"1"}"#)),
        ]);
        let f = findings(&p, &a, &HashMap::new());
        let c = codes(&f);
        assert!(c.contains(&"wrong-loader"), "{c:?}");
        assert!(c.contains(&"known-conflict"), "{c:?}");
        assert!(c.contains(&"overlap"), "{c:?}");
        assert!(c.contains(&"obsolete"), "{c:?}");
    }

    #[test]
    fn modrinth_declared_data() {
        let mut p = Pack::new(Format::Modrinth);
        p.minecraft = "1.21.1".into();
        p.loader = Loader::Fabric;
        p.entries.push(Entry::new("mods/x.jar"));
        p.entries.push(Entry::new("mods/y.jar"));
        let x = crate::modrinth::Version {
            project_id: "X".into(),
            version_number: "1".into(),
            loaders: vec!["forge".into()],
            game_versions: vec!["1.20.1".into()],
            dependencies: vec![
                crate::modrinth::Dependency {
                    project_id: Some("Z".into()),
                    dependency_type: "required".into(),
                    ..Default::default()
                },
                crate::modrinth::Dependency {
                    project_id: Some("Y".into()),
                    dependency_type: "incompatible".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let y = crate::modrinth::Version {
            project_id: "Y".into(),
            loaders: vec!["fabric".into()],
            game_versions: vec!["1.21.1".into()],
            ..Default::default()
        };
        let a = Analysis {
            infos: vec![
                Info {
                    mr: Some(x),
                    ..Default::default()
                },
                Info {
                    mr: Some(y),
                    ..Default::default()
                },
            ],
        };
        let mut names = HashMap::new();
        names.insert("Z".to_string(), "Zed".to_string());
        let f = findings(&p, &a, &names);
        let c = codes(&f);
        assert!(c.contains(&"missing-dependency"));
        assert!(c.contains(&"incompatible"));
        assert!(c.contains(&"wrong-loader"));
        assert!(c.contains(&"mc-mismatch"));
        assert!(f.iter().any(|f| f.title.contains("Zed")));
    }
}
