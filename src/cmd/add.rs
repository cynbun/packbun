use crate::Global;
use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::meta::DepKind;
use crate::model::{CurseForgeRef, Entry, Format, Kind, ModrinthRef, Pack, SideSupport};
use crate::modrinth::{Project, Version};
use crate::report::{self, dim};
use crate::rules::norm;
use anyhow::{Context, Result, bail};
use std::collections::{HashSet, VecDeque};
use std::path::Path;

fn pick_version(versions: Vec<Version>, allow_beta: bool) -> Option<Version> {
    let mut v = versions;
    v.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    if !allow_beta && let Some(r) = v.iter().find(|x| x.version_type == "release") {
        return Some(r.clone());
    }
    v.into_iter().next()
}

fn mr_entry(p: &Project, v: &Version, datapack_folder: bool) -> Option<Entry> {
    let f = v.primary_file()?;
    let kind = Kind::from_modrinth(&p.project_type);
    let folder = if datapack_folder {
        "datapacks"
    } else {
        match kind {
            Kind::ResourcePack => "resourcepacks",
            Kind::ShaderPack => "shaderpacks",
            _ => "mods",
        }
    };
    let mut e = Entry::new(format!(
        "{folder}/{}",
        crate::pack::safe_file_name(&f.filename)
    ));
    e.kind = if datapack_folder {
        Kind::DataPack
    } else {
        kind
    };
    e.name = p.title.clone();
    e.hashes.sha1 = Some(f.hashes.sha1.to_ascii_lowercase());
    e.hashes.sha512 = Some(f.hashes.sha512.to_ascii_lowercase());
    e.size = Some(f.size);
    e.source.urls = vec![f.url.clone()];
    e.source.modrinth = Some(ModrinthRef {
        project_id: p.id.clone(),
        version_id: v.id.clone(),
    });
    if p.server_side == "unsupported" {
        e.env.server = SideSupport::Unsupported;
    }
    if p.client_side == "unsupported" {
        e.env.client = SideSupport::Unsupported;
    }
    e.page = Some(p.page());
    Some(e)
}

/// Resolves a name to a Modrinth project: slug or id first, then search.
fn find_project(
    ctx: &Ctx,
    pack: &Pack,
    q: &str,
    say: &mut dyn FnMut(Event),
) -> Result<Option<Project>> {
    if let Some(p) = ctx.mr().project(q)? {
        return Ok(Some(p));
    }
    let f = vec![vec![
        "project_type:mod".to_string(),
        "project_type:resourcepack".to_string(),
        "project_type:shader".to_string(),
        "project_type:datapack".to_string(),
    ]];
    let mut f = f;
    if !pack.minecraft.is_empty() {
        f.push(vec![format!("versions:{}", pack.minecraft)]);
    }
    let hits = ctx.mr().search(q, &f, "relevance", 5)?;
    let Some(h) = hits.into_iter().next() else {
        return Ok(None);
    };
    say(Event::Picked {
        query: q.to_string(),
        title: h.title.clone(),
        slug: h.slug.clone(),
    });
    ctx.mr().project(&h.project_id)
}

/// What `resolve` found or did, in order. The command line prints each one
/// as it happens, the window collects them.
#[derive(Debug, Clone)]
pub enum Event {
    /// Not a slug; this search result was used instead.
    Picked {
        query: String,
        title: String,
        slug: String,
    },
    Added {
        title: String,
        version: String,
        needed_by: Option<String>,
    },
    AlreadyIn(String),
    /// Something to know about the file just added.
    Note(&'static str),
    NotFound(String),
    Problem(String),
}

fn print_event(e: Event) {
    match e {
        Event::Picked { query, title, slug } => println!(
            "  '{query}' is not a Modrinth slug; using the top search result: {title} ({slug})"
        ),
        Event::Added {
            title,
            version,
            needed_by,
        } => {
            let via = needed_by
                .map(|n| format!(" (needed by {n})"))
                .unwrap_or_default();
            let version = if version.is_empty() {
                version
            } else {
                format!(" {version}")
            };
            println!("  added {title}{version}{via}");
        }
        Event::AlreadyIn(t) => println!("  {t} is already in the pack"),
        Event::Note(n) => println!("    {}", dim(n)),
        Event::NotFound(t) => println!(
            "  {t}: nothing found on Modrinth. Try `{} search {t}`.",
            crate::brand::BIN
        ),
        Event::Problem(p) => println!("  {p}"),
    }
}

pub fn add(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    targets: &[String],
    output: Option<&Path>,
    no_deps: bool,
    allow_beta: bool,
) -> Result<i32> {
    if ctx.net.offline {
        bail!("add needs the network to find the files.");
    }
    let mut pack = super::load(g, path)?;
    let a = analyze(
        ctx,
        &mut pack,
        &Want {
            jars: Jars::Local,
            modrinth: true,
            curseforge: true,
        },
    );
    if pack.minecraft.is_empty() {
        bail!("the pack doesn't say which Minecraft version it's for. Pass --mc <version>.");
    }
    super::print_pack_header("add", &pack);
    let (added, problems) = resolve(
        ctx,
        &mut pack,
        &a,
        targets,
        no_deps,
        allow_beta,
        &mut print_event,
    )?;
    if added == 0 {
        println!("Nothing added.");
        return Ok(if problems > 0 { 1 } else { 0 });
    }
    let out = output.unwrap_or(path);
    super::save(ctx, &pack, out)?;
    report::print_notes(&ctx.take_notes());
    Ok(if problems > 0 { 1 } else { 0 })
}

/// Finds the projects and what they need, and puts them into the pack (in
/// memory). Gives back how many files were added and how many targets failed.
pub fn resolve(
    ctx: &Ctx,
    pack: &mut Pack,
    a: &Analysis,
    targets: &[String],
    no_deps: bool,
    allow_beta: bool,
    say: &mut dyn FnMut(Event),
) -> Result<(usize, usize)> {
    let mut have_mr: HashSet<String> = a
        .infos
        .iter()
        .filter_map(|i| i.mr.as_ref().map(|v| v.project_id.clone()))
        .collect();
    let mut have_cf: HashSet<u64> = pack
        .entries
        .iter()
        .filter_map(|e| e.source.curseforge.as_ref().map(|r| r.project_id))
        .collect();
    let present: HashSet<String> = (0..pack.entries.len())
        .flat_map(|i| a.ids(pack, i))
        .map(|s| norm(&s))
        .collect();
    let loaders = super::mr_loaders(pack);
    let mc_owned = pack.minecraft.clone();
    let mc = [mc_owned.as_str()];
    let mut queue: VecDeque<(String, Option<String>)> =
        targets.iter().map(|t| (t.clone(), None)).collect();
    let mut added = 0;
    let mut problems = 0;
    while let Some((target, needed_by)) = queue.pop_front() {
        let via = needed_by
            .as_ref()
            .map(|n| format!(" (needed by {n})"))
            .unwrap_or_default();
        if let Some(cf_id) = target.strip_prefix("cf:") {
            match add_cf(ctx, pack, cf_id, allow_beta, &mut have_cf, say) {
                Ok(Some((name, deps))) => {
                    say(Event::Added {
                        title: name.clone(),
                        version: String::new(),
                        needed_by: needed_by.clone(),
                    });
                    added += 1;
                    if !no_deps {
                        for d in deps {
                            queue.push_back((format!("cf:{d}"), Some(name.clone())));
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    say(Event::Problem(format!("{target}: {e:#}")));
                    problems += 1;
                }
            }
            continue;
        }
        let Some(p) = find_project(ctx, pack, &target, say)? else {
            say(Event::NotFound(target));
            problems += 1;
            continue;
        };
        if have_mr.contains(&p.id) || (needed_by.is_some() && present.contains(&norm(&p.slug))) {
            if needed_by.is_none() {
                say(Event::AlreadyIn(p.title));
            }
            continue;
        }
        let kind = Kind::from_modrinth(&p.project_type);
        let mut datapack_folder = false;
        let versions = match kind {
            Kind::Mod => ctx.mr().project_versions(&p.id, &loaders, &mc)?,
            Kind::DataPack => {
                let v = ctx.mr().project_versions(&p.id, &loaders, &mc)?;
                if v.is_empty() {
                    datapack_folder = true;
                    ctx.mr().project_versions(&p.id, &["datapack"], &mc)?
                } else {
                    v
                }
            }
            _ => ctx.mr().project_versions(&p.id, &[], &mc)?,
        };
        let Some(v) = pick_version(versions, allow_beta) else {
            say(Event::Problem(format!(
                "{}: no version for {} {} on Modrinth{via}",
                p.title, pack.loader, pack.minecraft
            )));
            problems += 1;
            continue;
        };
        let Some(e) = mr_entry(&p, &v, datapack_folder) else {
            say(Event::Problem(format!(
                "{}: the version has no files",
                p.title
            )));
            problems += 1;
            continue;
        };
        if pack.entries.iter().any(|x| x.path == e.path) {
            say(Event::AlreadyIn(p.title));
            continue;
        }
        say(Event::Added {
            title: p.title.clone(),
            version: v.version_number.clone(),
            needed_by: needed_by.clone(),
        });
        if datapack_folder {
            say(Event::Note(
                "this is a plain data pack; it needs a global data pack mod (Paxi, Open Loader) or copy it into each world",
            ));
        }
        if pack.format == Format::CurseForge {
            say(Event::Note(
                "not a CurseForge file, so it goes into overrides. Check that its licence allows redistribution.",
            ));
        }
        have_mr.insert(p.id.clone());
        pack.entries.push(e);
        added += 1;
        if !no_deps {
            for d in &v.dependencies {
                if d.dependency_type == "required"
                    && let Some(pid) = &d.project_id
                    && !have_mr.contains(pid)
                {
                    queue.push_back((pid.clone(), Some(p.title.clone())));
                }
            }
        }
    }
    Ok((added, problems))
}

/// Adds a CurseForge project. Returns its name and required dependency ids.
fn add_cf(
    ctx: &Ctx,
    pack: &mut Pack,
    id_or_slug: &str,
    allow_beta: bool,
    have: &mut HashSet<u64>,
    say: &mut dyn FnMut(Event),
) -> Result<Option<(String, Vec<u64>)>> {
    let cf = ctx.cf();
    if !cf.available() {
        bail!("{}", crate::curseforge::NO_KEY);
    }
    let m = match id_or_slug.parse::<u64>() {
        Ok(id) => cf.mods(&[id])?.remove(&id),
        Err(_) => cf.by_slug(id_or_slug)?,
    };
    let Some(m) = m else {
        bail!("no CurseForge project '{id_or_slug}'");
    };
    if have.contains(&m.id) {
        say(Event::AlreadyIn(m.name));
        return Ok(None);
    }
    let kind = m
        .class_id
        .map(Kind::from_curseforge_class)
        .unwrap_or(Kind::Mod);
    let loader = (kind == Kind::Mod).then_some(pack.loader);
    let mut files = cf.mod_files(m.id, Some(&pack.minecraft), loader)?;
    files.sort_by(|a, b| b.file_date.cmp(&a.file_date));
    let f = files
        .iter()
        .find(|f| allow_beta || f.release_type == 1)
        .or(files.first())
        .with_context(|| {
            format!(
                "{} has no file for {} {}",
                m.name, pack.loader, pack.minecraft
            )
        })?
        .clone();
    if f.download_url.is_none() && pack.format != Format::CurseForge {
        bail!(
            "{}: the author doesn't allow downloads outside the CurseForge app, so it can only go into a CurseForge pack",
            m.name
        );
    }
    let folder = match kind {
        Kind::ResourcePack => "resourcepacks",
        Kind::ShaderPack => "shaderpacks",
        _ => "mods",
    };
    let mut e = Entry::new(format!(
        "{folder}/{}",
        crate::pack::safe_file_name(&f.file_name)
    ));
    e.kind = kind;
    e.name = m.name.clone();
    e.hashes.sha1 = f.sha1();
    e.hashes.murmur2 = Some(f.file_fingerprint as u32);
    e.size = Some(f.file_length);
    if let Some(u) = &f.download_url {
        e.source.urls = vec![u.clone()];
    }
    e.source.curseforge = Some(CurseForgeRef {
        project_id: m.id,
        file_id: f.id,
    });
    e.page = Some(m.links.website_url.clone()).filter(|u| !u.is_empty());
    if pack.format == Format::Modrinth {
        say(Event::Note(
            "CurseForge file in a .mrpack: it keeps its forgecdn link, which Modrinth won't accept for upload",
        ));
        // mrpack needs sha512, which CurseForge doesn't give us.
        let bytes = ctx.fetch(&e)?;
        e.set_bytes_hashes(&bytes);
    }
    have.insert(m.id);
    pack.entries.push(e);
    let deps = f
        .dependencies
        .iter()
        .filter(|d| d.relation_type == 3 && !have.contains(&d.mod_id))
        .map(|d| d.mod_id)
        .collect();
    Ok(Some((m.name, deps)))
}

fn exact_match(pack: &Pack, a: &Analysis, i: usize, q: &str) -> bool {
    let q = norm(q);
    let e = &pack.entries[i];
    norm(&a.name(pack, i)) == q
        || norm(e.file_name()) == q
        || norm(&crate::analyze::display_file_name(e)) == q
        || a.ids(pack, i).iter().any(|id| norm(id) == q)
}

pub fn remove(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    queries: &[String],
    output: Option<&Path>,
) -> Result<i32> {
    let mut pack = super::load(g, path)?;
    let a = analyze(
        ctx,
        &mut pack,
        &Want {
            jars: Jars::Cached,
            modrinth: true,
            curseforge: false,
        },
    );
    super::print_pack_header("remove", &pack);
    let mut gone: Vec<usize> = Vec::new();
    for q in queries {
        let exact: Vec<usize> = (0..pack.entries.len())
            .filter(|&i| exact_match(&pack, &a, i, q))
            .collect();
        let hits = if exact.is_empty() {
            let lq = q.to_ascii_lowercase();
            (0..pack.entries.len())
                .filter(|&i| {
                    a.name(&pack, i).to_ascii_lowercase().contains(&lq)
                        || pack.entries[i]
                            .file_name()
                            .to_ascii_lowercase()
                            .contains(&lq)
                })
                .collect()
        } else {
            exact
        };
        match hits.len() {
            0 => bail!(
                "nothing in the pack matches '{q}'. `{} info <pack> --list` shows what's there.",
                crate::brand::BIN
            ),
            1 => gone.push(hits[0]),
            _ if hits.iter().all(|&i| {
                a.infos[i].mr.as_ref().map(|v| &v.project_id)
                    == a.infos[hits[0]].mr.as_ref().map(|v| &v.project_id)
                    && a.infos[i].mr.is_some()
            }) =>
            {
                gone.extend(hits)
            }
            _ => {
                let names: Vec<String> = hits
                    .iter()
                    .map(|&i| format!("{} ({})", a.name(&pack, i), pack.entries[i].file_name()))
                    .collect();
                bail!(
                    "'{q}' matches several files, be more specific:\n  {}",
                    names.join("\n  ")
                );
            }
        }
    }
    gone.sort();
    gone.dedup();
    for i in dependents(&pack, &a, &gone) {
        println!(
            "  {} {} depends on something you're removing",
            report::paint("33;1", "[warn ]"),
            a.name(&pack, i)
        );
    }
    for &i in &gone {
        println!(
            "  removed {} ({})",
            a.name(&pack, i),
            pack.entries[i].file_name()
        );
    }
    drop_entries(&mut pack, &gone);
    let out = output.unwrap_or(path);
    super::save(ctx, &pack, out)?;
    Ok(0)
}

/// Entries that need something from `gone` and would be left without it.
pub fn dependents(pack: &Pack, a: &Analysis, gone: &[usize]) -> Vec<usize> {
    let mut out = Vec::new();
    let gone_ids: HashSet<String> = gone.iter().flat_map(|&i| a.ids(pack, i)).collect();
    let gone_projects: HashSet<String> = gone
        .iter()
        .filter_map(|&i| a.infos[i].mr.as_ref().map(|v| v.project_id.clone()))
        .collect();
    for i in 0..pack.entries.len() {
        if gone.contains(&i) {
            continue;
        }
        let by_meta = a
            .meta(pack, i)
            .map(|m| {
                m.deps
                    .iter()
                    .any(|d| d.kind == DepKind::Required && gone_ids.contains(&d.id))
            })
            .unwrap_or(false);
        let by_mr = a.infos[i].mr.as_ref().is_some_and(|v| {
            v.dependencies.iter().any(|d| {
                d.dependency_type == "required"
                    && d.project_id
                        .as_ref()
                        .is_some_and(|p| gone_projects.contains(p))
            })
        });
        if by_meta || by_mr {
            out.push(i);
        }
    }
    out
}

pub fn drop_entries(pack: &mut Pack, gone: &[usize]) {
    let mut idx = 0;
    pack.entries.retain(|_| {
        let keep = !gone.contains(&idx);
        idx += 1;
        keep
    });
}
