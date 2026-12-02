use crate::Global;
use crate::analyze::{Analysis, Ctx, Jars, Want, analyze, guess_id};
use crate::model::{Kind, Pack};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    pub version: String,
    pub kind: Kind,
    pub file: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Diff {
    pub old: String,
    pub new: String,
    pub minecraft: Option<(String, String)>,
    pub loader: Option<(String, String)>,
    pub added: Vec<Item>,
    pub removed: Vec<Item>,
    pub updated: Vec<(Item, Item)>,
    pub config_added: Vec<String>,
    pub config_removed: Vec<String>,
    pub config_changed: Vec<String>,
}

/// Every key an entry can be matched by. A jar can show up with metadata in
/// one pack and only a Modrinth id in the other, so matching tries them all.
fn keys(pack: &Pack, a: &Analysis, i: usize) -> Vec<String> {
    let e = &pack.entries[i];
    let mut k = Vec::new();
    if let Some(m) = a.meta(pack, i)
        && !m.id.is_empty()
    {
        k.push(format!("id:{}", m.id));
    }
    if let Some(v) = &a.infos[i].mr {
        k.push(format!("mr:{}", v.project_id));
    }
    if let Some(r) = &e.source.modrinth {
        k.push(format!("mr:{}", r.project_id));
    }
    if let Some(p) = &a.infos[i].mrp {
        k.push(format!("id:{}", p.slug));
    }
    if let Some(r) = &e.source.curseforge {
        k.push(format!("cf:{}", r.project_id));
    }
    k.dedup();
    k
}

fn items(pack: &Pack, a: &Analysis) -> Vec<(Vec<String>, String, Item)> {
    (0..pack.entries.len())
        .map(|i| {
            let e = &pack.entries[i];
            let mut version = a.version(pack, i);
            if version.is_empty() {
                version = e.file_name().to_string();
            }
            (
                keys(pack, a, i),
                format!("{:?}:{}", e.kind, guess_id(e.file_name())),
                Item {
                    name: a.name(pack, i),
                    version,
                    kind: e.kind,
                    file: e.file_name().to_string(),
                },
            )
        })
        .collect()
}

pub fn compute(old: &Pack, oa: &Analysis, new: &Pack, na: &Analysis) -> Diff {
    let mut d = Diff {
        old: format!("{} {}", old.name, old.version).trim().to_string(),
        new: format!("{} {}", new.name, new.version).trim().to_string(),
        ..Default::default()
    };
    if old.minecraft != new.minecraft {
        d.minecraft = Some((old.minecraft.clone(), new.minecraft.clone()));
    }
    if old.loader != new.loader || old.loader_version != new.loader_version {
        d.loader = Some((
            format!("{} {}", old.loader, old.loader_version),
            format!("{} {}", new.loader, new.loader_version),
        ));
    }
    let o = items(old, oa);
    let n = items(new, na);
    let mut used = vec![false; o.len()];
    let mut pair: Vec<Option<usize>> = vec![None; n.len()];
    // Strong keys first, then the file name guess.
    for (ni, (nk, _, _)) in n.iter().enumerate() {
        if let Some(oi) =
            (0..o.len()).find(|&oi| !used[oi] && o[oi].0.iter().any(|k| nk.contains(k)))
        {
            used[oi] = true;
            pair[ni] = Some(oi);
        }
    }
    for (ni, (_, nf, _)) in n.iter().enumerate() {
        if pair[ni].is_none()
            && let Some(oi) = (0..o.len()).find(|&oi| !used[oi] && &o[oi].1 == nf)
        {
            used[oi] = true;
            pair[ni] = Some(oi);
        }
    }
    for (ni, (_, _, item)) in n.iter().enumerate() {
        match pair[ni] {
            None => d.added.push(item.clone()),
            Some(oi) => {
                let prev = &o[oi].2;
                if prev.file != item.file || prev.version != item.version {
                    d.updated.push((prev.clone(), item.clone()));
                }
            }
        }
    }
    for (oi, (_, _, item)) in o.iter().enumerate() {
        if !used[oi] {
            d.removed.push(item.clone());
        }
    }
    let sort = |v: &mut Vec<Item>| v.sort_by_key(|i| (i.kind, i.name.to_ascii_lowercase()));
    sort(&mut d.added);
    sort(&mut d.removed);
    d.updated
        .sort_by_key(|(a, _)| (a.kind, a.name.to_ascii_lowercase()));
    let hash_map = |p: &Pack| -> BTreeMap<String, String> {
        p.overrides
            .iter()
            .map(|o| (o.path.clone(), crate::hash::sha1(&o.bytes)))
            .collect()
    };
    let (oo, no) = (hash_map(old), hash_map(new));
    for (p, h) in &no {
        match oo.get(p) {
            None => d.config_added.push(p.clone()),
            Some(x) if x != h => d.config_changed.push(p.clone()),
            _ => {}
        }
    }
    for p in oo.keys() {
        if !no.contains_key(p) {
            d.config_removed.push(p.clone());
        }
    }
    d
}

fn label(i: &Item) -> String {
    match i.kind {
        Kind::Mod => String::new(),
        k => format!(" ({})", k.label()),
    }
}

pub fn markdown(d: &Diff) -> String {
    let mut s = format!("# {} -> {}\n\n", d.old, d.new);
    if let Some((a, b)) = &d.minecraft {
        s.push_str(&format!("Minecraft {a} -> {b}\n\n"));
    }
    if let Some((a, b)) = &d.loader {
        s.push_str(&format!("Loader {a} -> {b}\n\n"));
    }
    if !d.added.is_empty() {
        s.push_str(&format!("## Added ({})\n\n", d.added.len()));
        for i in &d.added {
            s.push_str(&format!("- {} {}{}\n", i.name, i.version, label(i)));
        }
        s.push('\n');
    }
    if !d.removed.is_empty() {
        s.push_str(&format!("## Removed ({})\n\n", d.removed.len()));
        for i in &d.removed {
            s.push_str(&format!("- {}{}\n", i.name, label(i)));
        }
        s.push('\n');
    }
    if !d.updated.is_empty() {
        s.push_str(&format!("## Updated ({})\n\n", d.updated.len()));
        for (a, b) in &d.updated {
            s.push_str(&format!(
                "- {}: {} -> {}{}\n",
                b.name,
                a.version,
                b.version,
                label(b)
            ));
        }
        s.push('\n');
    }
    let changes = d.config_added.len() + d.config_removed.len() + d.config_changed.len();
    if changes > 0 {
        s.push_str(&format!("## Config ({changes} files)\n\n"));
        for (what, list) in [
            ("added", &d.config_added),
            ("changed", &d.config_changed),
            ("removed", &d.config_removed),
        ] {
            for p in list.iter().take(40) {
                s.push_str(&format!("- `{p}` {what}\n"));
            }
            if list.len() > 40 {
                s.push_str(&format!("- ...and {} more {what}\n", list.len() - 40));
            }
        }
        s.push('\n');
    }
    if d.added.is_empty()
        && d.removed.is_empty()
        && d.updated.is_empty()
        && changes == 0
        && d.minecraft.is_none()
        && d.loader.is_none()
    {
        s.push_str("No changes.\n");
    }
    s
}

pub fn run(
    ctx: &Ctx,
    g: &Global,
    old: &Path,
    new: &Path,
    output: Option<&Path>,
    json: bool,
) -> Result<i32> {
    let want = Want {
        jars: Jars::Cached,
        modrinth: true,
        curseforge: true,
    };
    let mut op = super::load(g, old)?;
    let oa = analyze(ctx, &mut op, &want);
    let mut np = super::load(g, new)?;
    let na = analyze(ctx, &mut np, &want);
    let d = compute(&op, &oa, &np, &na);
    let notes = ctx.take_notes();
    if json {
        crate::report::json_out(&serde_json::json!({ "diff": d, "notes": notes }))?;
        return Ok(0);
    }
    let md = markdown(&d);
    match output {
        Some(p) => {
            crate::net::write_atomic(p, md.as_bytes())?;
            println!("Wrote {}", p.display());
        }
        None => print!("{md}"),
    }
    for n in notes {
        eprintln!("note: {n}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::Info;
    use crate::model::{Entry, Format, ModrinthRef, OverrideFile, OverrideSide};

    fn entry(file: &str, project: &str) -> Entry {
        let mut e = Entry::new(format!("mods/{file}"));
        e.source.modrinth = Some(ModrinthRef {
            project_id: project.into(),
            version_id: file.into(),
        });
        e
    }

    #[test]
    fn changelog() {
        let mut a = Pack::new(Format::Modrinth);
        a.name = "P".into();
        a.version = "1.0".into();
        a.minecraft = "1.21.1".into();
        a.entries = vec![entry("sodium-0.5.jar", "S"), entry("old-1.jar", "O")];
        a.overrides.push(OverrideFile {
            path: "config/a".into(),
            side: OverrideSide::Both,
            bytes: b"1".to_vec(),
        });
        let mut b = a.clone();
        b.version = "1.1".into();
        b.entries = vec![entry("sodium-0.6.jar", "S"), entry("new-1.jar", "N")];
        b.overrides[0].bytes = b"2".to_vec();
        let an = |p: &Pack| Analysis {
            infos: vec![Info::default(); p.entries.len()],
        };
        let d = compute(&a, &an(&a), &b, &an(&b));
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.removed.len(), 1);
        assert_eq!(d.updated.len(), 1);
        assert_eq!(d.config_changed, vec!["config/a".to_string()]);
        let md = markdown(&d);
        assert!(md.contains("# P 1.0 -> P 1.1"));
        assert!(md.contains("## Updated (1)"));
    }
}
