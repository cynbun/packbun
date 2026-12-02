use crate::analyze::{Analysis, Ctx, Jars, Want, analyze};
use crate::model::{Kind, Pack};
use crate::{Global, ListFormat};
use anyhow::Result;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    #[serde(skip)]
    pub index: usize,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    /// "client", "server" or "both".
    pub side: &'static str,
    pub link: String,
    pub file: String,
}

/// Everything in the pack that isn't disabled, by kind and name.
pub fn rows(pack: &Pack, a: &Analysis) -> Vec<Row> {
    let mut rows: Vec<Row> = (0..pack.entries.len())
        .filter(|&i| !pack.entries[i].is_disabled())
        .map(|i| {
            let e = &pack.entries[i];
            let client = a.client_only(pack, i);
            Row {
                index: i,
                name: a.name(pack, i),
                version: a.version(pack, i),
                kind: e.kind,
                side: if client {
                    "client"
                } else if e.env.server_only() {
                    "server"
                } else {
                    "both"
                },
                link: e.page.clone().unwrap_or_default(),
                file: e.file_name().to_string(),
            }
        })
        .collect();
    rows.sort_by_key(|r| (r.kind, r.name.to_ascii_lowercase()));
    rows
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn esc_md(s: &str) -> String {
    s.replace('|', "\\|")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

fn esc_csv(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn run(
    ctx: &Ctx,
    g: &Global,
    path: &Path,
    format: ListFormat,
    output: Option<&Path>,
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
    let rows = rows(&pack, &a);
    let s = render(&pack, &rows, format)?;
    match output {
        Some(p) => {
            crate::net::write_atomic(p, s.as_bytes())?;
            println!("Wrote {} ({} entries)", p.display(), rows.len());
        }
        None => print!("{s}"),
    }
    for n in ctx.take_notes() {
        eprintln!("note: {n}");
    }
    Ok(0)
}

pub fn render(pack: &Pack, rows: &[Row], format: ListFormat) -> Result<String> {
    let title = format!("{} {}", pack.name, pack.version).trim().to_string();
    let mut s = String::new();
    match format {
        ListFormat::Json => {
            s = serde_json::to_string_pretty(
                &serde_json::json!({ "pack": title, "minecraft": pack.minecraft, "loader": pack.loader, "files": rows }),
            )?
        }
        ListFormat::Csv => {
            s.push_str("name,version,type,side,link,file\n");
            for r in rows {
                s.push_str(&format!(
                    "{},{},{},{},{},{}\n",
                    esc_csv(&r.name),
                    esc_csv(&r.version),
                    r.kind.label(),
                    r.side,
                    esc_csv(&r.link),
                    esc_csv(&r.file)
                ));
            }
        }
        ListFormat::Txt => {
            s.push_str(&format!("{title} ({})\n", pack.platform()));
            let mut last = None;
            for r in rows {
                if last != Some(r.kind) {
                    s.push_str(&format!("\n{}s\n", super::info::capitalize(r.kind.label())));
                    last = Some(r.kind);
                }
                let side = if r.side == "both" {
                    String::new()
                } else {
                    format!(" [{}]", r.side)
                };
                s.push_str(&format!("  {} {}{side}\n", r.name, r.version));
            }
        }
        ListFormat::Md => {
            s.push_str(&format!("# {title}\n\n{}\n", pack.platform()));
            let mut last = None;
            for r in rows {
                if last != Some(r.kind) {
                    s.push_str(&format!(
                        "\n## {}s ({})\n\n| Name | Version | Side |\n|---|---|---|\n",
                        super::info::capitalize(r.kind.label()),
                        rows.iter().filter(|x| x.kind == r.kind).count()
                    ));
                    last = Some(r.kind);
                }
                let name = if r.link.is_empty() {
                    esc_md(&r.name)
                } else {
                    format!("[{}]({})", esc_md(&r.name), r.link)
                };
                s.push_str(&format!(
                    "| {name} | {} | {} |\n",
                    esc_md(&r.version),
                    r.side
                ));
            }
        }
        ListFormat::Html => {
            s.push_str(&format!(
                "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>{t}</title>\n<style>body{{font-family:sans-serif;max-width:60em;margin:2em auto;padding:0 1em}}td,th{{padding:.2em .8em;text-align:left}}tr:nth-child(even){{background:#8881}}</style></head><body>\n<h1>{t}</h1>\n<p>{p}</p>\n",
                t = esc_html(&title),
                p = esc_html(&pack.platform())
            ));
            let mut last = None;
            for r in rows {
                if last != Some(r.kind) {
                    if last.is_some() {
                        s.push_str("</table>\n");
                    }
                    s.push_str(&format!(
                        "<h2>{}s</h2>\n<table><tr><th>Name</th><th>Version</th><th>Side</th></tr>\n",
                        esc_html(&super::info::capitalize(r.kind.label()))
                    ));
                    last = Some(r.kind);
                }
                let name = if r.link.is_empty() {
                    esc_html(&r.name)
                } else {
                    format!(
                        "<a href=\"{}\">{}</a>",
                        esc_html(&r.link),
                        esc_html(&r.name)
                    )
                };
                s.push_str(&format!(
                    "<tr><td>{name}</td><td>{}</td><td>{}</td></tr>\n",
                    esc_html(&r.version),
                    r.side
                ));
            }
            if last.is_some() {
                s.push_str("</table>\n");
            }
            s.push_str("</body></html>\n");
        }
    }
    Ok(s)
}
