//! How to start a server for a pack: Java version, flags and command, and how
//! to use them at home, on a rented machine or in a hosting panel.

use crate::cmd::optimize::java_for;
use crate::model::{Loader, Pack};
use crate::version::compare;
use serde::Serialize;

/// Java's garbage collector. Which one is best depends on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Gc {
    G1,
    /// Shorter pauses, needs Java 21, more memory and more CPU cores.
    Zgc,
}

/// The G1 settings most servers use (Aikar's), for a young generation sized to
/// Minecraft's many short-lived objects.
const G1: &str = "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 \
-XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:+AlwaysPreTouch \
-XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 -XX:G1MixedGCLiveThresholdPercent=90 \
-XX:G1RSetUpdatingPauseTimePercent=5 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem \
-XX:MaxTenuringThreshold=1";
const G1_SMALL: &str = "-XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 \
-XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20 -XX:InitiatingHeapOccupancyPercent=15";
const G1_BIG: &str = "-XX:G1NewSizePercent=40 -XX:G1MaxNewSizePercent=50 \
-XX:G1HeapRegionSize=16M -XX:G1ReservePercent=15 -XX:InitiatingHeapOccupancyPercent=20";
const ZGC: &str =
    "-XX:+UseZGC -XX:+AlwaysPreTouch -XX:+DisableExplicitGC -XX:+PerfDisableSharedMem";

#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Launch {
    pub java: u32,
    pub memory_gb: u32,
    pub gc: Gc,
    /// `-Xms8G -Xmx8G`
    pub memory: String,
    /// Everything after the memory.
    pub flags: String,
    /// What starts the server, typed in its folder.
    pub command: String,
    /// Forge 1.17+ and NeoForge read their flags from this file.
    pub args_file: Option<&'static str>,
    pub why: Vec<Step>,
    pub how: Vec<Step>,
}

impl Launch {
    /// Memory and flags on one line.
    pub fn args(&self) -> String {
        format!("{} {}", self.memory, self.flags)
    }
}

/// The collector to start with.
pub fn best_gc(java: u32, memory_gb: u32) -> Gc {
    if java >= 21 && memory_gb >= 16 {
        Gc::Zgc
    } else {
        Gc::G1
    }
}

/// Whether the loader starts through run.sh / run.bat and user_jvm_args.txt.
pub fn uses_args_file(pack: &Pack) -> bool {
    match pack.loader {
        Loader::NeoForge => true,
        Loader::Forge => compare(&pack.minecraft, "1.17").is_ge(),
        _ => false,
    }
}

/// The jar that starts the server, when it isn't a run script.
pub fn server_jar(pack: &Pack) -> String {
    match pack.loader {
        Loader::Fabric => "fabric-server-launch.jar".into(),
        Loader::Quilt => "quilt-server-launch.jar".into(),
        Loader::Forge if !pack.loader_version.is_empty() => {
            format!("forge-{}-{}.jar", pack.minecraft, pack.loader_version)
        }
        _ => "server.jar".into(),
    }
}

pub fn flags(mc: &str, java: u32, memory_gb: u32, gc: Gc) -> String {
    let mut f = match gc {
        Gc::Zgc if java >= 21 => {
            let mut f = ZGC.to_string();
            if java < 24 {
                // The only kind there is from Java 24 on, where the option is gone.
                f.push_str(" -XX:+ZGenerational");
            }
            f
        }
        _ if memory_gb > 12 => format!("{G1} {G1_BIG}"),
        _ => format!("{G1} {G1_SMALL}"),
    };
    if java >= 25 {
        f.push_str(" -XX:+UseCompactObjectHeaders");
    }
    if compare(mc, "1.17").is_ge() && compare(mc, "1.18").is_le() {
        f.push_str(" -Dlog4j2.formatMsgNoLookups=true");
    }
    f
}

fn step(title: impl Into<String>, text: impl Into<String>) -> Step {
    Step {
        title: title.into(),
        text: text.into(),
    }
}

/// Start settings for a pack's server.
pub fn server(pack: &Pack, memory_gb: u32, gc: Gc) -> Launch {
    let java = java_for(&pack.minecraft);
    let gc = if java < 21 { Gc::G1 } else { gc };
    let memory = format!("-Xms{memory_gb}G -Xmx{memory_gb}G");
    let flags = flags(&pack.minecraft, java, memory_gb, gc);
    let file = uses_args_file(pack);
    let jar = server_jar(pack);
    let command = if file {
        "run.bat nogui (Windows) or sh run.sh nogui (Linux)".to_string()
    } else {
        format!("java {memory} {flags} -jar {jar} nogui")
    };

    let mut why = vec![
        step(
            format!("Java {java}"),
            format!(
                "Minecraft {} needs it. Older versions won't start, and newer ones can break mods.",
                if pack.minecraft.is_empty() {
                    "(version unknown, so this is a guess)"
                } else {
                    &pack.minecraft
                }
            ),
        ),
        step(
            "-Xms and -Xmx the same",
            "The server takes all its memory at the start instead of growing in steps, which would cause pauses. Leave 1 to 2 GB of the machine's memory for the system.",
        ),
        match gc {
            Gc::G1 => step(
                "G1 with these settings",
                "Cleans up memory in small portions, so players notice less of it. Works well on almost every server.",
            ),
            Gc::Zgc => step(
                "ZGC",
                "Cleans up while the game keeps running, so there are hardly any pauses. It wants 16 GB or more and spare CPU cores. If the server gets slower with it, use G1.",
            ),
        },
    ];
    if java >= 25 {
        why.push(step(
            "Compact object headers",
            "A Java 25 feature that makes objects smaller, so the same pack needs less memory.",
        ));
    }
    if flags.contains("log4j2") {
        why.push(step(
            "log4j2.formatMsgNoLookups",
            "Closes the Log4Shell hole that this Minecraft version shipped with.",
        ));
    } else if !pack.minecraft.is_empty()
        && compare(&pack.minecraft, "1.7").is_ge()
        && compare(&pack.minecraft, "1.17").is_lt()
    {
        why.push(step(
            "Log4Shell",
            "This Minecraft version has a security hole that a flag alone can't close. Use an up to date loader build, which fixes it, or Mojang's log4j2 config file before opening the server to others.",
        ));
    }

    let mut how = Vec::new();
    if file {
        how.push(step(
            "On your own PC or a rented machine",
            format!(
                "Run the {} installer once with: java -jar installer.jar --installServer. Put the arguments into user_jvm_args.txt, on one line or one per line, then start with run.bat or sh run.sh. Don't change run.bat itself; the installer writes it again on updates.",
                pack.loader
            ),
        ));
        how.push(step(
            "Hosting panel",
            "If the panel has a field for JVM arguments or extra startup flags, paste the flags there. If it only starts run.sh, edit user_jvm_args.txt in the file manager. Leave out -Xms and -Xmx when the panel sets the memory.",
        ));
    } else {
        how.push(step(
            "On your own PC or a rented machine",
            format!(
                "Open a terminal in the server folder (the one with {jar}) and run the command. To not type it every time, save it as start.bat on Windows or start.sh on Linux. A server pack made here has both already."
            ),
        ));
        how.push(step(
            "Hosting panel",
            format!(
                "Set the server jar to {jar} and Java to {java}. Paste only the flags into the field for JVM arguments or startup flags. Leave out -Xms and -Xmx, because the panel sets the memory, and give it about 1 GB less than the plan has."
            ),
        ));
    }
    if pack.loader == Loader::Quilt {
        how.push(step(
            "Getting the Quilt server",
            format!(
                "Download the Quilt installer from quiltmc.org and run: java -jar quilt-installer.jar install server {} {} --install-dir=. --download-server",
                pack.minecraft, pack.loader_version
            ),
        ));
    }
    if pack.loader == Loader::Forge && !file {
        how.push(step(
            "Getting the Forge server",
            "Run the installer once with: java -jar installer.jar --installServer. Some versions name the jar with -universal at the end.",
        ));
    }
    how.push(step(
        "First start",
        "The server stops once and writes eula.txt. Read the Minecraft EULA, set eula=true, and start it again.",
    ));
    how.push(step(
        "Check that it helps",
        "The spark mod shows what's slow: /spark tps for the speed and /spark gc for memory pauses. If pauses are short and it still lags, the cause is a mod or the view distance, not Java.",
    ));

    Launch {
        java,
        memory_gb,
        gc,
        memory,
        flags,
        command,
        args_file: file.then_some("user_jvm_args.txt"),
        why,
        how,
    }
}

/// Everything as plain text, for the README in a server pack.
pub fn text(l: &Launch) -> String {
    let mut s = format!(
        "Java {}, {} GB\n\nMemory:  {}\nFlags:   {}\nStart:   {}\n",
        l.java, l.memory_gb, l.memory, l.flags, l.command
    );
    if let Some(f) = l.args_file {
        s.push_str(&format!("The memory and flags go into {f}.\n"));
    }
    for (head, list) in [("Why these", &l.why), ("How to use them", &l.how)] {
        s.push_str(&format!("\n{head}\n"));
        for x in list {
            s.push_str(&format!("- {}: {}\n", x.title, x.text));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Format;

    fn pack(mc: &str, loader: Loader, v: &str) -> Pack {
        let mut p = Pack::new(Format::Modrinth);
        p.minecraft = mc.into();
        p.loader = loader;
        p.loader_version = v.into();
        p
    }

    #[test]
    fn settings_follow_loader_and_version() {
        let l = server(&pack("26.1", Loader::Fabric, "0.19"), 8, Gc::G1);
        assert_eq!(l.java, 25);
        assert!(l.command.contains("-jar fabric-server-launch.jar nogui"));
        assert!(l.flags.contains("UseCompactObjectHeaders"));
        assert!(l.args_file.is_none());

        let l = server(&pack("1.21.1", Loader::NeoForge, "21.1"), 8, Gc::Zgc);
        assert_eq!((l.java, l.args_file), (21, Some("user_jvm_args.txt")));
        assert!(l.flags.contains("ZGenerational"));
        assert!(!l.flags.contains("UseG1GC") && !l.flags.contains("CompactObject"));

        let l = server(&pack("1.16.5", Loader::Forge, "36.2"), 6, Gc::Zgc);
        assert_eq!((l.java, l.gc), (8, Gc::G1), "no ZGC on Java 8");
        assert!(l.command.contains("forge-1.16.5-36.2.jar"));

        assert!(!flags("26.1", 25, 20, Gc::Zgc).contains("ZGenerational"));
        assert!(flags("1.20.1", 17, 16, Gc::G1).contains("G1HeapRegionSize=16M"));
        assert!(flags("1.18", 17, 6, Gc::G1).contains("log4j2"));
        assert!(!flags("1.18.2", 17, 6, Gc::G1).contains("log4j2"));
        assert_eq!(best_gc(21, 8), Gc::G1);
        assert_eq!(best_gc(25, 16), Gc::Zgc);
    }
}
