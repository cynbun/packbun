//! Everything Packbun does, used by both programs: the command line
//! (`src/main.rs`) and the window (`src/gui/`).

#[macro_use]
pub mod brand;
pub mod analyze;
pub mod assistant;
pub mod cli;
pub mod cmd;
pub mod curseforge;
pub mod hash;
pub mod launch;
pub mod launchers;
pub mod meta;
pub mod model;
pub mod modrinth;
pub mod net;
pub mod pack;
pub mod report;
pub mod rules;
pub mod version;

pub use cli::*;
