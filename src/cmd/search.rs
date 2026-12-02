use crate::analyze::Ctx;
use crate::model::Loader;
use crate::report::{self, bold, dim};
use crate::{Global, ProjectType, SourceSel};
use anyhow::{Result, bail};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub source: &'static str,
    pub title: String,
    pub slug: String,
    pub id: String,
    pub downloads: u64,
    pub description: String,
    pub link: String,
    /// For the window; not part of `--json`.
    #[serde(skip)]
    pub icon: Option<String>,
}

impl Row {
    /// What `add` takes for this project.
    pub fn add_name(&self) -> String {
        if self.source == "modrinth" {
            self.slug.clone()
        } else {
            format!("cf:{}", self.id)
        }
    }
}

pub fn mr_type(k: ProjectType) -> &'static str {
    match k {
        ProjectType::Mod => "mod",
        ProjectType::Resourcepack => "resourcepack",
        ProjectType::Shader => "shader",
        ProjectType::Datapack => "datapack",
        ProjectType::Modpack => "modpack",
    }
}

fn cf_class(k: ProjectType) -> u32 {
    match k {
        ProjectType::Mod => 6,
        ProjectType::Resourcepack => 12,
        ProjectType::Shader => 6552,
        ProjectType::Datapack => 6945,
        ProjectType::Modpack => crate::curseforge::CLASS_MODPACK,
    }
}

pub fn run(
    ctx: &Ctx,
    g: &Global,
    query: &str,
    kind: ProjectType,
    source: SourceSel,
    limit: usize,
    json: bool,
) -> Result<i32> {
    if ctx.net.offline {
        bail!("search needs the network.");
    }
    let loader = match &g.loader {
        Some(l) => Some(Loader::parse(l).ok_or_else(|| {
            anyhow::anyhow!("unknown loader '{l}'. Use fabric, quilt, forge or neoforge.")
        })?),
        None => None,
    };
    let (rows, notes) = find(ctx, query, kind, loader, g.mc.as_deref(), source, limit)?;
    if json {
        report::json_out(&serde_json::json!({ "results": rows, "notes": notes }))?;
        return Ok(0);
    }
    if rows.is_empty() {
        println!("No results for \"{query}\".");
    }
    let mut last = "";
    for r in &rows {
        if r.source != last {
            report::section(if r.source == "modrinth" {
                "Modrinth"
            } else {
                "CurseForge"
            });
            last = r.source;
        }
        let add = r.add_name();
        println!(
            "  {}  {}  {}",
            bold(&r.title),
            dim(&format!("{} downloads", report::count(r.downloads))),
            dim(&format!("add as: {add}"))
        );
        println!("    {}", report::clip(&r.description, 96));
        println!("    {}", dim(&r.link));
    }
    report::print_notes(&notes);
    Ok(0)
}

/// Searches and gives back the results and notes about what was skipped.
pub fn find(
    ctx: &Ctx,
    query: &str,
    kind: ProjectType,
    loader: Option<Loader>,
    mc: Option<&str>,
    source: SourceSel,
    limit: usize,
) -> Result<(Vec<Row>, Vec<String>)> {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    if source != SourceSel::Curseforge {
        let loaders: Vec<&str> = match (kind, loader) {
            (ProjectType::Mod | ProjectType::Modpack, Some(l)) => vec![l.modrinth()],
            _ => vec![],
        };
        let f = crate::modrinth::facets(mr_type(kind), &loaders, mc);
        let index = if query.trim().is_empty() {
            "downloads"
        } else {
            "relevance"
        };
        match ctx.mr().search(query, &f, index, limit) {
            Ok(hits) => rows.extend(hits.into_iter().map(|h| Row {
                source: "modrinth",
                link: h.page(),
                icon: h.icon_url,
                title: h.title,
                id: h.project_id,
                slug: h.slug,
                downloads: h.downloads,
                description: h.description,
            })),
            Err(e) => notes.push(format!("Modrinth search failed: {e:#}")),
        }
    }
    if source != SourceSel::Modrinth {
        let cf = ctx.cf();
        if cf.available() {
            let l = if kind == ProjectType::Mod {
                loader
            } else {
                None
            };
            match cf.search(query, cf_class(kind), mc, l, limit) {
                Ok(mods) => rows.extend(mods.into_iter().map(|m| Row {
                    source: "curseforge",
                    link: m.links.website_url.clone(),
                    icon: m.icon(),
                    title: m.name,
                    id: m.id.to_string(),
                    slug: m.slug,
                    downloads: m.download_count as u64,
                    description: m.summary,
                })),
                Err(e) => notes.push(format!("CurseForge search failed: {e:#}")),
            }
        } else if source == SourceSel::Curseforge {
            bail!("{}", crate::curseforge::NO_KEY);
        } else {
            notes.push(format!(
                "CurseForge not searched. {}",
                crate::curseforge::NO_KEY
            ));
        }
    }
    Ok((rows, notes))
}
