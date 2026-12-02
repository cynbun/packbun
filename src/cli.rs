//! The command line: arguments and help texts.

use crate::brand;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = brand::BIN,
    version = brand::VERSION,
    about = brand::ABOUT,
    long_about = None,
    after_help = concat!(
        "Packs can be a .mrpack, a CurseForge .zip, or an instance folder (Prism, MultiMC, ",
        "the CurseForge app, or a plain .minecraft).\n",
        "Set CURSEFORGE_API_KEY to include CurseForge in lookups. Without it, CurseForge parts are skipped and each command says so."
    )
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub cmd: Command,
}

#[derive(Args, Clone)]
pub struct Global {
    /// Don't use the network. Cached answers are still used.
    #[arg(long, global = true)]
    pub offline: bool,
    /// Ignore cached API answers and ask again (downloaded files stay cached).
    #[arg(long, global = true)]
    pub refresh: bool,
    /// Don't read or write the cache at all.
    #[arg(long, global = true)]
    pub no_cache: bool,
    /// Treat the pack as this Minecraft version (when it doesn't say, or to try another).
    #[arg(long, global = true, value_name = "VERSION")]
    pub mc: Option<String>,
    /// Treat the pack as this loader: fabric, quilt, forge, neoforge.
    #[arg(long, global = true, value_name = "LOADER")]
    pub loader: Option<String>,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum Target {
    Modrinth,
    Curseforge,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum SourceSel {
    Modrinth,
    Curseforge,
    Both,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum ProjectType {
    Mod,
    Resourcepack,
    Shader,
    Datapack,
    Modpack,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum Side {
    Client,
    Server,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum ListFormat {
    Md,
    Html,
    Txt,
    Csv,
    Json,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum RecommendPart {
    Perf,
    Addons,
    Shaders,
    Resourcepacks,
    Pairings,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum GcChoice {
    Auto,
    G1,
    Zgc,
}

#[derive(Subcommand)]
pub enum Command {
    /// Start a new, empty pack (.mrpack, CurseForge .zip, or a folder).
    #[command(after_help = concat!(
        "Example:\n  ", name!(), " new MyPack.mrpack --mc 1.21.1 --loader fabric\n  ",
        name!(), " add MyPack.mrpack sodium lithium"))]
    New {
        /// Output path. The extension picks the format: .mrpack, .zip, or none for a folder.
        output: PathBuf,
        /// Pack name. Default: the file name.
        #[arg(long)]
        name: Option<String>,
        /// Loader version. Default: the newest stable one (looked up online).
        #[arg(long = "loader-version")]
        loader_version: Option<String>,
    },

    /// Show what's in a pack: platform, counts, sizes, and optionally every file.
    #[command(after_help = concat!("Example:\n  ", name!(), " info MyPack.mrpack --list"))]
    Info {
        pack: PathBuf,
        /// List every file.
        #[arg(long)]
        list: bool,
        /// Look up names on Modrinth/CurseForge for the list.
        #[arg(long)]
        names: bool,
        #[arg(long)]
        json: bool,
    },

    /// Find compatibility problems: missing or wrong-version dependencies,
    /// declared conflicts, duplicates, wrong loader, MC mismatch, known bad pairs.
    #[command(
        after_help = concat!("Exit code is 1 when errors are found, so it works in scripts and CI.\n\nExample:\n  ", name!(), " check MyPack.mrpack\n  ", name!(), " check ~/.local/share/PrismLauncher/instances/MyPack --json")
    )]
    Check {
        pack: PathBuf,
        /// Don't download jars the pack only links to; check those from Modrinth/CurseForge data only.
        #[arg(long)]
        no_download: bool,
        #[arg(long)]
        json: bool,
    },

    /// List available updates for the pack's mods (nothing is changed).
    #[command(after_help = concat!("Example:\n  ", name!(), " updates MyPack.mrpack"))]
    Updates {
        pack: PathBuf,
        /// Also offer beta and alpha versions.
        #[arg(long)]
        allow_beta: bool,
        #[arg(long)]
        json: bool,
    },

    /// Update mods and write the result. With no names, updates everything.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " update MyPack.mrpack sodium lithium -o MyPack-new.mrpack\n  ", name!(), " update MyPack.mrpack --dry-run")
    )]
    Update {
        pack: PathBuf,
        /// Only these (Modrinth slug, mod id, or file name).
        mods: Vec<String>,
        /// Output file or folder. Default: next to the input with "-updated". Pass the input itself to update in place.
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        allow_beta: bool,
        /// Show what would change without writing anything.
        #[arg(long)]
        dry_run: bool,
    },

    /// Check which mods already have versions for another Minecraft version.
    #[command(
        name = "upgrade-check",
        after_help = concat!("Example:\n  ", name!(), " upgrade-check MyPack.mrpack --to 1.21.4")
    )]
    UpgradeCheck {
        pack: PathBuf,
        /// Minecraft version you want to move to.
        #[arg(long)]
        to: String,
        /// Also check against another loader, e.g. moving Forge -> NeoForge.
        #[arg(long = "to-loader")]
        to_loader: Option<String>,
        #[arg(long)]
        json: bool,
    },

    /// Suggest performance mods, add-ons and fixes for mods you have, shaders and resource packs.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " recommend MyPack.mrpack\n  ", name!(), " recommend MyPack.mrpack --only addons --limit 5")
    )]
    Recommend {
        pack: PathBuf,
        /// Only one part of the report.
        #[arg(long, value_enum)]
        only: Option<RecommendPart>,
        /// Suggestions per section (add-ons: per mod).
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// How many of the pack's mods to look for add-ons for (most downloaded first).
        #[arg(long, default_value_t = 25)]
        mods: usize,
        #[arg(long)]
        json: bool,
    },

    /// Find dead weight and easy wins (duplicates, obsolete mods, client-only
    /// mods without side info, bundled jars that could be downloads) and give JVM advice.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " optimize MyPack.mrpack\n  ", name!(), " optimize MyPack.mrpack --apply -o MyPack-optimized.mrpack")
    )]
    Optimize {
        pack: PathBuf,
        /// Apply the safe fixes and write a new pack.
        #[arg(long)]
        apply: bool,
        /// Where --apply writes. Default: next to the input with "-optimized".
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// With --apply, also remove mods the rules call obsolete.
        #[arg(long)]
        remove_obsolete: bool,
        #[arg(long)]
        json: bool,
    },

    /// Search Modrinth (and CurseForge with a key).
    #[command(
        after_help = concat!("Example:\n  ", name!(), " search \"create addon\" --loader neoforge --mc 1.21.1\n  ", name!(), " search bsl --type shader")
    )]
    Search {
        query: String,
        #[arg(long = "type", value_enum, default_value = "mod")]
        kind: ProjectType,
        #[arg(long, value_enum, default_value = "both")]
        source: SourceSel,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },

    /// Add mods, resource packs or shaders, with their required dependencies.
    #[command(after_help = concat!(
        "Names are Modrinth slugs or ids (sodium, AANobbMI), or a search term if no project matches.\n",
        "Use cf:<project id> or cf:<slug> for CurseForge (needs CURSEFORGE_API_KEY).\n\n",
        "Example:\n  ", name!(), " add MyPack.mrpack sodium iris\n  ", name!(), " add ./instance cf:238222"))]
    Add {
        pack: PathBuf,
        #[arg(required = true)]
        projects: Vec<String>,
        /// Write here instead of changing the pack in place.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Don't add required dependencies.
        #[arg(long)]
        no_deps: bool,
        #[arg(long)]
        allow_beta: bool,
    },

    /// Remove mods or other files by slug, mod id, title or file name.
    #[command(after_help = concat!("Example:\n  ", name!(), " remove MyPack.mrpack optifabric"))]
    Remove {
        pack: PathBuf,
        #[arg(required = true)]
        mods: Vec<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Convert between Modrinth (.mrpack) and CurseForge (.zip). Also turns an
    /// instance folder into either.
    #[command(after_help = concat!(
        "To CurseForge: files are matched by fingerprint. Files not on CurseForge (or every file, ",
        "without an API key) go into overrides, and you get a licence warning for each.\n",
        "To Modrinth: CurseForge files are matched on Modrinth by sha1. The rest go into overrides, ",
        "or keep their CurseForge link with --keep-cf-urls (Modrinth won't accept that pack for upload).\n\n",
        "Example:\n  ", name!(), " convert MyPack.mrpack --to curseforge\n  ", name!(), " convert MyPack.zip --to modrinth -o MyPack.mrpack"))]
    Convert {
        pack: PathBuf,
        #[arg(long, value_enum)]
        to: Target,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Keep forgecdn.net links for files that aren't on Modrinth.
        #[arg(long)]
        keep_cf_urls: bool,
    },

    /// Build a server pack: server-side mods, configs, a start script and the loader.
    #[command(
        name = "server-pack",
        after_help = concat!("Example:\n  ", name!(), " server-pack MyPack.mrpack -o server/\n  ", name!(), " server-pack MyPack.mrpack -o MyPack-server.zip")
    )]
    ServerPack {
        pack: PathBuf,
        /// A folder, or a path ending in .zip.
        #[arg(short, long)]
        output: PathBuf,
        /// Don't download the loader's server jar or installer.
        #[arg(long)]
        no_loader: bool,
        /// Memory for the start script, e.g. 6G.
        #[arg(long)]
        memory: Option<String>,
    },

    /// Best Java settings to start a server for this pack, and how to use them.
    #[command(
        name = "server-flags",
        after_help = concat!("Example:\n  ", name!(), " server-flags MyPack.mrpack --memory 8G")
    )]
    ServerFlags {
        pack: PathBuf,
        /// Memory for the server, e.g. 8G. Default: a guess from the number of mods.
        #[arg(long)]
        memory: Option<String>,
        /// Garbage collector: g1 suits nearly every server, zgc wants 16 GB and spare cores.
        #[arg(long, value_enum, default_value = "auto")]
        gc: GcChoice,
        #[arg(long)]
        json: bool,
    },

    /// Download everything and lay the pack out as a playable game folder.
    #[command(after_help = concat!("Example:\n  ", name!(), " install MyPack.mrpack -o ./MyPack --prism"))]
    Install {
        pack: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum, default_value = "client")]
        side: Side,
        /// Make it a Prism Launcher instance (adds mmc-pack.json and instance.cfg).
        #[arg(long)]
        prism: bool,
    },

    /// Changelog between two versions of a pack, as Markdown.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " diff MyPack-1.0.mrpack MyPack-1.1.mrpack -o CHANGELOG.md")
    )]
    Diff {
        old: PathBuf,
        new: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },

    /// Mod list with names, versions, sides and links.
    #[command(after_help = concat!("Example:\n  ", name!(), " modlist MyPack.mrpack --format md -o MODS.md"))]
    Modlist {
        pack: PathBuf,
        #[arg(long, value_enum, default_value = "md")]
        format: ListFormat,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Identify loose jars and zips by hash on Modrinth and CurseForge.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " scan ~/Downloads/*.jar\n  ", name!(), " scan ./instance/mods")
    )]
    Scan {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },

    /// Read a crash report or latest.log and say which mod is likely at fault.
    /// With an instance folder, finds the right log itself and uses what the
    /// Crash Assistant mod recorded.
    #[command(
        after_help = concat!("Example:\n  ", name!(), " crash crash-reports/crash-2026-11-28_12.00.00-client.txt\n  ", name!(), " crash logs/latest.log --pack ./instance\n  ", name!(), " crash ./instance")
    )]
    Crash {
        log: PathBuf,
        /// The pack, to map class names and mixins to mods more reliably.
        #[arg(long)]
        pack: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },

    /// Find modpacks that launchers have installed here, and their logs.
    #[command(after_help = concat!(
        "Looks in the default places of the Modrinth App, Prism, PolyMC, MultiMC, CurseForge, ATLauncher, ",
        "GDLauncher, the FTB App, Technic and the Minecraft Launcher. Give folders to look there too.\n\n",
        "Example:\n  ", name!(), " instances --logs"))]
    Instances {
        /// Also look in these: an instance, or a folder full of them.
        folders: Vec<PathBuf>,
        /// Show each instance's logs and crash reports.
        #[arg(long)]
        logs: bool,
        #[arg(long)]
        json: bool,
    },

    /// Show or clear the download/API cache.
    Cache {
        #[arg(value_enum, default_value = "info")]
        action: CacheAction,
    },
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum CacheAction {
    Info,
    Clear,
}
