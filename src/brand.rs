//! The tool's name lives here and nowhere else. To rename the tool, change
//! the constants below, then `name` in Cargo.toml (crate + binary), the
//! `#define` lines in installer/windows/packbun.iss and `name=` in the
//! installer/linux scripts.

/// The command name as a literal, for `concat!` in help texts.
macro_rules! name {
    () => {
        "packbun"
    };
}

/// Shown in help text and report headers.
pub const NAME: &str = "Packbun";
/// The command people type. Keep in sync with `[package] name` in Cargo.toml.
pub const BIN: &str = "packbun";
/// The window program. Keep in sync with the second `[[bin]]` in Cargo.toml.
pub const GUI_BIN: &str = "packbun-gui";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Sent to Modrinth and CurseForge. No personal info, per Modrinth's rules
/// it only has to identify the tool.
pub const USER_AGENT: &str = concat!("packbun/", env!("CARGO_PKG_VERSION"), " (local tool)");
/// Folder name under the OS cache dir.
pub const DIR_NAME: &str = "packbun";
/// The folder name before the last rename; its cache is taken over once.
pub const OLD_DIR_NAME: &str = "deckhand";
/// One-line description used by `--help`.
pub const ABOUT: &str = "Packbun: check, fix, optimize and convert Minecraft modpacks (Modrinth .mrpack, CurseForge zip, instance folders)";
/// Environment variable that moves the cache folder.
pub const CACHE_ENV: &str = "PACKBUN_CACHE_DIR";
/// Environment variable that moves the window's settings folder.
pub const CONFIG_ENV: &str = "PACKBUN_CONFIG_DIR";
