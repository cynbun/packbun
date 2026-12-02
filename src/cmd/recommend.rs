use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::model::{Kind, Loader, Pack};
use crate::modrinth::{Hit, facets};
use crate::report::{self, bold, dim};
use crate::rules::{self, Present};
use crate::{Global, RecommendPart};
use anyhow::{Result, bail};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Rec {
    pub title: String,
    pub slug: String,
    pub why: String,
    pub link: String,
    pub downloads: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_mod: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// For the window; not part of `--json`.
    #[serde(skip)]
    pub icon: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub performance: Vec<Rec>,
    pub pairings: Vec<Rec>,
    pub addons: Vec<Rec>,
    pub shaders: Vec<Rec>,
    pub resourcepacks: Vec<Rec>,
}

fn present_ids(pack: &Pack, a: &Analysis) -> Present {
    let mut p = Present::default();
    for i in 0..pack.entries.len() {
        if pack.entries[i].is_disabled() {
            continue;
        }
        for id in a.ids(pack, i) {
            p.insert(&id);
        }
    }
    p
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn run(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    only: Option<RecommendPart>,
    limit: usize,
    max_mods: usize,
    json: bool,
) -> Result<i32> {
    if ctx.net.offline {
        bail!(
            "recommend needs the network: every suggestion is checked live on Modrinth for your loader and version."
        );
    }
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
    if pack.minecraft.is_empty() {
        bail!("the pack doesn't say which Minecraft version it's for. Pass --mc <version>.");
    }
    let want = |p: RecommendPart| only.is_none() || only == Some(p);
    let r = collect(ctx, &pack, &a, only, limit, max_mods);

    if json {
        report::json_out(&serde_json::json!({ "recommendations": r, "notes": ctx.take_notes() }))?;
        return Ok(0);
    }
    super::print_pack_header("recommend", &pack);
    let quoted = super::check::shell_quote(&path.display().to_string());
    print_section(
        "Performance mods you don't have yet",
        &r.performance,
        want(RecommendPart::Perf),
    );
    print_section(
        "Goes well with what you have",
        &r.pairings,
        want(RecommendPart::Pairings),
    );
    print_section(
        "Add-ons and fixes for mods in the pack",
        &r.addons,
        want(RecommendPart::Addons),
    );
    print_section("Shaders", &r.shaders, want(RecommendPart::Shaders));
    print_section(
        "Resource packs",
        &r.resourcepacks,
        want(RecommendPart::Resourcepacks),
    );
    println!();
    println!(
        "{}",
        dim(&format!(
            "Add any of these with: {} add {quoted} <slug>",
            crate::brand::BIN
        ))
    );
    report::print_notes(&ctx.take_notes());
    Ok(0)
}

/// Every suggestion for a pack, checked on Modrinth for its loader and version.
pub fn collect(
    ctx: &Ctx,
    pack: &Pack,
    a: &Analysis,
    only: Option<RecommendPart>,
    limit: usize,
    max_mods: usize,
) -> Report {
    let present = present_ids(pack, a);
    let in_pack: HashSet<String> = a
        .infos
        .iter()
        .filter_map(|i| i.mr.as_ref().map(|v| v.project_id.clone()))
        .collect();
    let want = |p: RecommendPart| only.is_none() || only == Some(p);
    let mut r = Report::default();

    if want(RecommendPart::Perf) && pack.loader != Loader::Vanilla {
        ctx.net.monitor.hint("looking for performance mods");
        r.performance = perf(ctx, pack, &present);
    }
    if want(RecommendPart::Pairings) {
        ctx.net.monitor.hint("looking for things that pair well");
        r.pairings = pairings(ctx, pack, &present, &in_pack);
    }
    if want(RecommendPart::Addons) && pack.loader != Loader::Vanilla {
        r.addons = addons(ctx, pack, a, &in_pack, limit, max_mods);
        let shown: HashSet<String> = r
            .performance
            .iter()
            .chain(r.pairings.iter())
            .map(|x| x.slug.clone())
            .collect();
        let obsolete: Vec<String> = rules::rules()
            .obsolete
            .iter()
            .filter(|o| {
                crate::version::compare(&pack.minecraft, &o.since) != std::cmp::Ordering::Less
            })
            .map(|o| rules::norm(&o.id))
            .collect();
        r.addons
            .retain(|x| !shown.contains(&x.slug) && !obsolete.contains(&rules::norm(&x.slug)));
    }
    if want(RecommendPart::Shaders) {
        ctx.net.monitor.hint("looking for shaders");
        r.shaders = shaders(ctx, pack, &present, &in_pack, limit);
    }
    if want(RecommendPart::Resourcepacks) {
        ctx.net.monitor.hint("looking for resource packs");
        r.resourcepacks = resource_packs(ctx, pack, &in_pack, limit);
        let paired: HashSet<String> = r.pairings.iter().map(|x| x.slug.clone()).collect();
        r.resourcepacks.retain(|x| !paired.contains(&x.slug));
        r.shaders.retain(|x| !paired.contains(&x.slug));
    }
    r
}

fn print_section(title: &str, recs: &[Rec], wanted: bool) {
    if !wanted {
        return;
    }
    report::section(title);
    if recs.is_empty() {
        println!("  {}", dim("nothing to suggest"));
        return;
    }
    let mut last_for: Option<&str> = None;
    for rec in recs {
        if let Some(f) = rec.for_mod.as_deref()
            && last_for != Some(f)
        {
            println!("  {}", dim(&format!("for {f}:")));
            last_for = Some(f);
        }
        let indent = if rec.for_mod.is_some() { "    " } else { "  " };
        let dl = if rec.downloads > 0 {
            format!(
                "  {}",
                dim(&format!("{} downloads", report::count(rec.downloads)))
            )
        } else {
            String::new()
        };
        println!("{indent}{} ({}){dl}", bold(&rec.title), rec.slug);
        println!("{indent}  {}", report::clip(&rec.why, 100));
    }
}

fn perf(ctx: &Ctx, pack: &Pack, present: &Present) -> Vec<Rec> {
    let loaders = super::mr_loaders(pack);
    let mc = [pack.minecraft.as_str()];
    let todo: Vec<&rules::Perf> = rules::rules()
        .perf
        .iter()
        .filter(|p| present.any(&p.present).is_empty())
        .collect();
    let mut out: Vec<(usize, Rec)> = todo
        .par_iter()
        .enumerate()
        .filter_map(|(n, p)| {
            for slug in &p.slugs {
                let versions = match ctx.mr().project_versions(slug, &loaders, &mc) {
                    Ok(v) => v,
                    Err(e) => {
                        ctx.net_failed("Modrinth version lookup", &e);
                        return None;
                    }
                };
                if !versions.is_empty() {
                    let proj = ctx.mr().project(slug).ok().flatten();
                    let side = if p.side == "client" {
                        " (client side)"
                    } else {
                        ""
                    };
                    return Some((
                        n,
                        Rec {
                            title: proj
                                .as_ref()
                                .map(|p| p.title.clone())
                                .unwrap_or_else(|| p.name.clone()),
                            slug: slug.clone(),
                            why: format!("{}{side}", p.what),
                            link: format!("https://modrinth.com/mod/{slug}"),
                            downloads: proj.as_ref().map(|p| p.downloads).unwrap_or(0),
                            for_mod: None,
                            kind: None,
                            icon: proj.and_then(|p| p.icon_url),
                        },
                    ));
                }
            }
            None
        })
        .collect();
    out.sort_by_key(|(n, _)| *n);
    out.into_iter().map(|(_, r)| r).collect()
}

fn pairings(ctx: &Ctx, pack: &Pack, present: &Present, in_pack: &HashSet<String>) -> Vec<Rec> {
    let mc = [pack.minecraft.as_str()];
    let loaders = super::mr_loaders(pack);
    let todo: Vec<&rules::Suggest> = rules::rules()
        .suggest
        .iter()
        .filter(|s| s.when.iter().all(|w| present.has(w)) && present.any(&s.unless).is_empty())
        .collect();
    todo.par_iter()
        .filter_map(|s| {
            let p = ctx.mr().project(&s.slug).ok().flatten()?;
            if in_pack.contains(&p.id) || present.has(&p.slug) {
                return None;
            }
            let l: Vec<&str> = if p.project_type == "mod" {
                loaders.clone()
            } else {
                vec![]
            };
            if ctx.mr().project_versions(&p.id, &l, &mc).ok()?.is_empty() {
                return None;
            }
            Some(Rec {
                title: p.title.clone(),
                slug: p.slug.clone(),
                why: s.why.clone(),
                link: p.page(),
                downloads: p.downloads,
                for_mod: None,
                kind: Some(p.project_type.clone()),
                icon: p.icon_url.clone(),
            })
        })
        .collect()
}

/// Words that suggest a project extends or patches another one.
const ADDON_WORDS: &[&str] = &[
    "addon",
    "add-on",
    "extension",
    "integration",
    "compat",
    "expansion",
];

fn related(hit: &Hit, parent: &str) -> bool {
    let p = squash(parent);
    if p.len() < 4 {
        return false;
    }
    let title = squash(&hit.title);
    if title == p {
        return false;
    }
    if title.contains(&p) {
        return true;
    }
    let desc = hit.description.to_ascii_lowercase();
    let pl = parent.to_ascii_lowercase();
    squash(&desc).contains(&p)
        && (ADDON_WORDS.iter().any(|w| desc.contains(w))
            || desc.contains(&format!("for {pl}"))
            || desc.contains(&format!("fixes {pl}"))
            || desc.contains(&format!("{pl} fix")))
}

fn addons(
    ctx: &Ctx,
    pack: &Pack,
    a: &Analysis,
    in_pack: &HashSet<String>,
    limit: usize,
    max_mods: usize,
) -> Vec<Rec> {
    let loaders = super::mr_loaders(pack);
    let mut parents: Vec<&crate::modrinth::Project> = (0..pack.entries.len())
        .filter(|&i| pack.entries[i].kind == Kind::Mod && !pack.entries[i].is_disabled())
        .filter_map(|i| a.infos[i].mrp.as_ref())
        .filter(|p| !p.is_library())
        .collect();
    parents.sort_by_key(|x| std::cmp::Reverse(x.downloads));
    parents.dedup_by(|x, y| x.id == y.id);
    parents.truncate(max_mods);
    let f = facets("mod", &loaders, Some(&pack.minecraft));
    let progress = ctx.net.monitor.count("looking for add-ons", parents.len());
    let found: Vec<(usize, Vec<Rec>)> = parents
        .par_iter()
        .enumerate()
        .map(|(n, parent)| {
            let hits = ctx.mr().search(&parent.title, &f, "relevance", 30);
            progress.tick();
            let hits = match hits {
                Ok(h) => h,
                Err(e) => {
                    ctx.net_failed("Modrinth search", &e);
                    return (n, vec![]);
                }
            };
            let mut hits: Vec<Hit> = hits
                .into_iter()
                .filter(|h| h.project_id != parent.id && !in_pack.contains(&h.project_id))
                .filter(|h| related(h, &parent.title))
                .collect();
            hits.sort_by_key(|x| std::cmp::Reverse(x.downloads));
            hits.retain(|h| h.downloads >= 10_000);
            hits.truncate(limit);
            let recs = hits
                .into_iter()
                .map(|h| {
                    let d = h.description.to_ascii_lowercase();
                    let tag = if d.contains("fix")
                        || d.contains("patch")
                        || h.title.to_ascii_lowercase().contains("fix")
                    {
                        "fix: "
                    } else {
                        ""
                    };
                    Rec {
                        link: h.page(),
                        why: format!("{tag}{}", h.description),
                        title: h.title,
                        slug: h.slug,
                        downloads: h.downloads,
                        for_mod: Some(parent.title.clone()),
                        kind: None,
                        icon: h.icon_url,
                    }
                })
                .collect();
            (n, recs)
        })
        .collect();
    let mut found = found;
    found.sort_by_key(|(n, _)| *n);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, recs) in found {
        for r in recs {
            if seen.insert(r.slug.clone()) {
                out.push(r);
            }
        }
    }
    out
}

fn installed_names(pack: &Pack, kind: Kind) -> Vec<String> {
    pack.entries
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| squash(e.file_name()))
        .collect()
}

fn already_have(installed: &[String], title: &str) -> bool {
    let t = squash(title);
    t.len() >= 3 && installed.iter().any(|f| f.contains(&t))
}

fn shaders(
    ctx: &Ctx,
    pack: &Pack,
    present: &Present,
    in_pack: &HashSet<String>,
    limit: usize,
) -> Vec<Rec> {
    let shader_loader = if present.has("iris") || present.has("oculus") {
        Some("iris")
    } else if present.has("optifine") || present.has("optifabric") {
        Some("optifine")
    } else {
        None
    };
    let Some(sl) = shader_loader else {
        // Suggest a shader loader instead.
        let slug = match pack.loader {
            Loader::Fabric | Loader::Quilt => "iris",
            Loader::NeoForge
                if crate::version::compare(&pack.minecraft, "1.21") != std::cmp::Ordering::Less =>
            {
                "iris"
            }
            Loader::Forge | Loader::NeoForge => "oculus",
            Loader::Vanilla => return vec![],
        };
        let loaders = super::mr_loaders(pack);
        let ok = ctx
            .mr()
            .project_versions(slug, &loaders, &[pack.minecraft.as_str()])
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !ok {
            return vec![];
        }
        let p = ctx.mr().project(slug).ok().flatten();
        return vec![Rec {
            title: p.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| slug.into()),
            slug: slug.into(),
            why: "no shader loader in the pack yet; this one runs shader packs and works with Sodium/Embeddium".into(),
            link: format!("https://modrinth.com/mod/{slug}"),
            downloads: p.as_ref().map(|p| p.downloads).unwrap_or(0),
            for_mod: None,
            kind: Some("mod".into()),
            icon: p.and_then(|p| p.icon_url),
        }];
    };
    let installed = installed_names(pack, Kind::ShaderPack);
    let f = vec![
        vec!["project_type:shader".to_string()],
        vec![format!("categories:{sl}")],
    ];
    let hits = match ctx
        .mr()
        .search("", &f, "downloads", limit + installed.len() + 2)
    {
        Ok(h) => h,
        Err(e) => {
            ctx.net_failed("Modrinth shader search", &e);
            return vec![];
        }
    };
    hits.into_iter()
        .filter(|h| !in_pack.contains(&h.project_id) && !already_have(&installed, &h.title))
        .take(limit)
        .map(|h| Rec {
            link: h.page(),
            why: h.description.clone(),
            title: h.title,
            slug: h.slug,
            downloads: h.downloads,
            for_mod: None,
            kind: Some("shader".into()),
            icon: h.icon_url,
        })
        .collect()
}

fn resource_packs(ctx: &Ctx, pack: &Pack, in_pack: &HashSet<String>, limit: usize) -> Vec<Rec> {
    let installed = installed_names(pack, Kind::ResourcePack);
    let f = facets("resourcepack", &[], Some(&pack.minecraft));
    let hits = match ctx
        .mr()
        .search("", &f, "downloads", limit + installed.len() + 5)
    {
        Ok(h) => h,
        Err(e) => {
            ctx.net_failed("Modrinth resource pack search", &e);
            return vec![];
        }
    };
    hits.into_iter()
        .filter(|h| !in_pack.contains(&h.project_id) && !already_have(&installed, &h.title))
        .take(limit)
        .map(|h| Rec {
            link: h.page(),
            why: h.description.clone(),
            title: h.title,
            slug: h.slug,
            downloads: h.downloads,
            for_mod: None,
            kind: Some("resourcepack".into()),
            icon: h.icon_url,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addon_relation() {
        let h = |t: &str, d: &str| Hit {
            title: t.into(),
            description: d.into(),
            ..Default::default()
        };
        assert!(related(
            &h("Create: Steam 'n' Rails", "Adds trains"),
            "Create"
        ));
        assert!(related(
            &h("Slice & Dice", "An addon for Create that adds a slicer"),
            "Create"
        ));
        assert!(!related(&h("Some Mod", "Create your own worlds"), "Create"));
        assert!(!related(&h("JEI", "x"), "JEI"));
        assert!(!related(&h("Bee Fix", "fixes bees"), "Bee"));
    }

    #[test]
    fn installed_shader_match() {
        let inst = vec![squash("ComplementaryReimagined_r5.2.2.zip")];
        assert!(already_have(&inst, "Complementary Reimagined"));
        assert!(!already_have(&inst, "BSL Shaders"));
    }
}
