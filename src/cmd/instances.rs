use crate::launchers::{Instance, find, logs};
use crate::report::{self, bold, dim};
use anyhow::Result;
use std::path::PathBuf;

pub fn run(extra: &[PathBuf], with_logs: bool, json: bool) -> Result<i32> {
    let list = find(extra);
    if json {
        let rows: Vec<_> = list
            .iter()
            .map(|i| {
                let mut v = serde_json::to_value(i).unwrap_or_default();
                if with_logs {
                    v["logs"] = serde_json::to_value(logs(&i.game)).unwrap_or_default();
                }
                v
            })
            .collect();
        report::json_out(&serde_json::json!({ "instances": rows }))?;
        return Ok(0);
    }
    report::header(&format!(
        "{} instances: {} found",
        crate::brand::NAME,
        list.len()
    ));
    if list.is_empty() {
        println!();
        println!("No launcher instances in the usual places. Give a folder to look in.");
        return Ok(0);
    }
    for i in &list {
        println!();
        println!("{}  {}", bold(&i.name), dim(&describe(i)));
        println!("    {}", i.dir.display());
        if with_logs {
            for l in logs(&i.game).iter().take(8) {
                println!(
                    "    {} {}",
                    dim(&format!("{}:", l.kind.label())),
                    l.path.display()
                );
            }
        }
    }
    println!();
    println!(
        "{}",
        dim(&format!(
            "Any of these folders works with the other commands, for example {} check <folder> or {} crash <folder>.",
            crate::brand::BIN,
            crate::brand::BIN
        ))
    );
    Ok(0)
}

/// "Prism, NeoForge 1.21.1, 120 mods"
pub fn describe(i: &Instance) -> String {
    let mut v = vec![i.launcher.clone()];
    match (&i.loader, &i.minecraft) {
        (Some(l), Some(m)) => v.push(format!("{l} {m}")),
        (Some(l), None) => v.push(l.to_string()),
        (None, Some(m)) => v.push(m.clone()),
        _ => {}
    }
    v.push(report::plural(i.mods, "mod"));
    v.join(", ")
}
