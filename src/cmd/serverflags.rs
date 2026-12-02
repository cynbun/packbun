use crate::launch::{Gc, best_gc, server, text};
use crate::report;
use crate::{GcChoice, Global};
use anyhow::{Result, bail};
use std::path::Path;

pub fn run(g: &Global, path: &Path, memory: Option<&str>, gc: GcChoice, json: bool) -> Result<i32> {
    let pack = super::load(g, path)?;
    let mem = match memory {
        Some(m) => match m.trim().trim_end_matches(['G', 'g']).parse::<u32>() {
            Ok(n) if (1..=1024).contains(&n) => n,
            _ => bail!("'{m}' isn't a memory size. Use whole gigabytes, for example 8G."),
        },
        None => super::optimize::memory_for(pack.mods().count(), false),
    };
    let java = super::optimize::java_for(&pack.minecraft);
    let gc = match gc {
        GcChoice::Auto => best_gc(java, mem),
        GcChoice::G1 => Gc::G1,
        GcChoice::Zgc => Gc::Zgc,
    };
    let l = server(&pack, mem, gc);
    if json {
        report::json_out(&l)?;
        return Ok(0);
    }
    super::print_pack_header("server-flags", &pack);
    println!();
    print!("{}", text(&l));
    Ok(0)
}
